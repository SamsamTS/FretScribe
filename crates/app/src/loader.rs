//! Background loading of audio tracks into the `AudioStore`. Workers decode and analyse; the
//! caller's `poll` installs results and applies streamed spectrogram chunks within a time budget.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use fretscribe_analysis::beatfit::{detect_onsets, onset_envelope};
use fretscribe_analysis::{compute_spectrogram_streaming, Spectrogram, SpectrogramChunk, SpectrogramParams, SpectrogramStream, WaveformPyramid};
use fretscribe_audio::{decode_file, PreparedAudio};

use crate::store::{AudioStore, TrackData};

const POLL_BUDGET: Duration = Duration::from_millis(4);
/// Share of a track's progress taken by decoding and analysis; the spectrogram takes the rest.
const READY_SHARE: f32 = 0.5;

#[derive(Clone, Debug, PartialEq)]
pub enum LoadEvent {
    Progress { fraction: f32, label: String },
    TrackReady { id: u64, duration_sec: f64 },
    SpectrogramUpdated { id: u64 },
    SpectrogramDone { id: u64 },
    TrackFailed { id: u64, error: String },
    Finished,
}

enum Msg {
    Ready(u64, Box<TrackData>, SpectrogramStream),
    Failed(u64, String),
}

struct Streaming {
    id: u64,
    chunks: Receiver<SpectrogramChunk>,
    frames: usize,
    done: usize,
}

pub struct LoadJob {
    rx: Receiver<Msg>,
    cancel: Arc<AtomicBool>,
    total: usize,
    /// Tracks still being decoded.
    waiting: Vec<u64>,
    finished_tracks: usize,
    streams: Vec<Streaming>,
    last_fraction: f32,
    finished: bool,
}

impl LoadJob {
    /// One worker per track; `output_rate` is the player's `output_rate()`.
    pub fn spawn(tracks: Vec<(u64, PathBuf)>, output_rate: u32, q: f32) -> LoadJob {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let total = tracks.len();
        let waiting = tracks.iter().map(|t| t.0).collect();
        for (id, path) in tracks {
            let (tx, cancel) = (tx.clone(), cancel.clone());
            thread::spawn(move || {
                let msg = match load_track(&path, output_rate, q, &cancel) {
                    Ok(Some((data, stream))) => Msg::Ready(id, Box::new(data), stream),
                    Ok(None) => return,
                    Err(error) => Msg::Failed(id, error),
                };
                let _ = tx.send(msg);
            });
        }
        LoadJob { rx, cancel, total, waiting, finished_tracks: 0, streams: Vec::new(), last_fraction: -1.0, finished: false }
    }

    /// Recomputes the spectrograms of `tracks` (id, audio, rate) with another Q, streaming into the stored ones.
    pub fn requantise(tracks: Vec<(u64, Arc<[f32]>, u32)>, q: f32) -> LoadJob {
        let streams = tracks
            .into_iter()
            .map(|(id, mono, rate)| {
                let s = compute_spectrogram_streaming(
                    mono,
                    rate,
                    &SpectrogramParams {
                        q,
                        ..SpectrogramParams::default()
                    },
                );
                Streaming {
                    id,
                    chunks: s.chunks,
                    frames: s.info.n_frames.max(1),
                    done: 0,
                }
            })
            .collect::<Vec<_>>();
        let (_, rx) = mpsc::channel();
        LoadJob {
            rx,
            cancel: Arc::new(AtomicBool::new(false)),
            total: streams.len(),
            waiting: Vec::new(),
            finished_tracks: 0,
            streams,
            last_fraction: -1.0,
            finished: false,
        }
    }

    /// Forgets the tracks not in `keep`: what still arrives for them is ignored.
    pub fn retain(&mut self, keep: &[u64]) {
        let before = self.waiting.len() + self.streams.len();
        self.waiting.retain(|id| keep.contains(id));
        self.streams.retain(|s| keep.contains(&s.id));
        self.total -= before - self.waiting.len() - self.streams.len();
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    pub fn poll(&mut self, store: &mut AudioStore) -> Vec<LoadEvent> {
        let mut events = Vec::new();
        loop {
            match self.rx.try_recv() {
                Ok(Msg::Ready(id, data, stream)) if self.waiting.contains(&id) => {
                    self.waiting.retain(|w| *w != id);
                    let mut data = *data;
                    data.spectrogram = Spectrogram::empty(&stream.info);
                    events.push(LoadEvent::TrackReady { id, duration_sec: data.duration_sec });
                    store.tracks.insert(id, data);
                    store.revision += 1;
                    self.streams.push(Streaming { id, chunks: stream.chunks, frames: stream.info.n_frames.max(1), done: 0 });
                }
                Ok(Msg::Failed(id, error)) if self.waiting.contains(&id) => {
                    self.waiting.retain(|w| *w != id);
                    self.finished_tracks += 1;
                    events.push(LoadEvent::TrackFailed { id, error });
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        self.apply_chunks(store, &mut events);
        if !self.finished && self.waiting.is_empty() && self.streams.is_empty() {
            self.finished = true;
            events.push(LoadEvent::Progress { fraction: 1.0, label: "Done".into() });
            events.push(LoadEvent::Finished);
        } else if !self.finished {
            let fraction = self.fraction();
            if fraction != self.last_fraction {
                self.last_fraction = fraction;
                let label = if !self.waiting.is_empty() { "Decoding and analysing audio" } else { "Computing spectrograms" };
                events.push(LoadEvent::Progress { fraction, label: label.into() });
            }
        }
        events
    }

    fn fraction(&self) -> f32 {
        if self.total == 0 {
            return 1.0;
        }
        let ready = (self.total - self.waiting.len() - self.streams.len() - self.finished_tracks) as f32;
        let streaming: f32 = self.streams.iter().map(|s| READY_SHARE + (1.0 - READY_SHARE) * s.done as f32 / s.frames as f32).sum();
        (ready + self.finished_tracks as f32 + streaming) / self.total as f32
    }

    fn apply_chunks(&mut self, store: &mut AudioStore, events: &mut Vec<LoadEvent>) {
        let start = Instant::now();
        let mut changed = false;
        for stream in &mut self.streams {
            let mut touched = false;
            let mut ended = false;
            while start.elapsed() < POLL_BUDGET || !touched {
                match stream.chunks.try_recv() {
                    Ok(chunk) => {
                        if let Some(t) = store.tracks.get_mut(&stream.id) {
                            t.spectrogram.apply_chunk(&chunk);
                        }
                        stream.done = stream.done.max(chunk.start_frame + chunk.n_frames);
                        touched = true;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        ended = true;
                        break;
                    }
                }
            }
            if touched {
                changed = true;
                events.push(LoadEvent::SpectrogramUpdated { id: stream.id });
            }
            if ended {
                stream.frames = 0;
                events.push(LoadEvent::SpectrogramDone { id: stream.id });
            }
        }
        if changed {
            store.revision += 1;
        }
        let before = self.streams.len();
        self.streams.retain(|s| s.frames != 0);
        self.finished_tracks += before - self.streams.len();
    }
}

impl Drop for LoadJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// `Ok(None)` when cancelled. The returned data has a placeholder spectrogram, replaced by the poll.
fn load_track(
    path: &PathBuf,
    rate: u32,
    q: f32,
    cancel: &AtomicBool,
) -> Result<Option<(TrackData, SpectrogramStream)>, String> {
    let mut decoded = decode_file(path).map_err(|e| e.to_string())?;
    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }
    // Moved out: preparing the playback audio only reads the interleaved channels.
    let mono: Arc<[f32]> = std::mem::take(&mut decoded.mono).into();
    let stream = compute_spectrogram_streaming(
        mono.clone(),
        decoded.sample_rate,
        &SpectrogramParams {
            q,
            ..SpectrogramParams::default()
        },
    );
    let (prepared, (pyramid, envelope)) = thread::scope(|s| {
        let prepared = s.spawn(|| PreparedAudio::new(&decoded, rate));
        let analysis = (WaveformPyramid::build(&mono, decoded.sample_rate), onset_envelope(&mono, decoded.sample_rate));
        (prepared.join(), analysis)
    });
    let prepared = prepared.map_err(|_| "audio preparation panicked".to_owned())?.map_err(|e| e.to_string())?;
    let onsets = detect_onsets(&envelope);
    let data = TrackData {
        prepared,
        sample_rate: decoded.sample_rate,
        duration_sec: decoded.duration_sec,
        spectrogram: Spectrogram::empty(&stream.info),
        pyramid: Arc::new(pyramid),
        mono,
        envelope,
        onsets,
    };
    Ok(Some((data, stream)))
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/app/loader.rs"]
pub(crate) mod tests;
