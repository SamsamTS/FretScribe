use std::error::Error;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};

use fretscribe_core::perform::PlayedNote;
use fretscribe_core::{PitchRef, Track, Tuning};
use rodio::cpal::{self, traits::HostTrait};
use rodio::{nz, ChannelCount, DeviceSinkBuilder, DeviceSinkError, MixerDeviceSink, SampleRate, Source};

use crate::engine::TrackState;
use crate::engine::{Command, Engine, Shared, SpeedMode, Trash, BLOCK_FRAMES, MAX_SPEED, MIN_SPEED};
use crate::error::{AudioError, Result};
use crate::focus::{focus_band, FocusBand};
use crate::resample::PreparedAudio;
use crate::sound::{Resolved, SoundSet};
use crate::synth;

/// One audio track of the mix, with its audio already prepared for this player's output rate (see
/// `PreparedAudio::new`), so installing it is cheap. `project_time = audio_time + offset_sec`, and the
/// offset may be negative (the first seconds of the file are then never heard).
#[derive(Clone, Debug)]
pub struct PreparedTrack {
    pub id: u64,
    pub audio: PreparedAudio,
    pub offset_sec: f64,
    pub volume: f32,
    pub muted: bool,
    pub solo: bool,
}

struct TrackInfo {
    id: u64,
    duration_sec: f64,
    offset_sec: f64,
}

/// What the guitar focus band is derived from; the app keeps it in step with the project.
struct FocusContext {
    tuning: Tuning,
    capo: u8,
    pitch: PitchRef,
}

impl Default for FocusContext {
    fn default() -> Self {
        Self { tuning: Tuning::standard(), capo: 0, pitch: PitchRef::default() }
    }
}

impl FocusContext {
    fn band(&self) -> FocusBand {
        focus_band(&self.tuning, self.capo, &self.pitch)
    }
}

#[derive(Default)]
struct State {
    focus: FocusContext,
    tracks: Vec<TrackInfo>,
    instrument: String,
    /// What the synth plays, to look instruments up by name.
    sound: Arc<Resolved>,
}

struct AudioThread {
    stop: Option<Sender<()>>,
    handle: Option<JoinHandle<()>>,
}

/// Transport and mixer front end. Every method takes `&self` and is cheap enough to call from a
/// UI frame: changes are queued to the audio thread and take effect at the next audio block.
pub struct Player {
    rate: u32,
    tx: Sender<Command>,
    /// What the engine replaced, to free here.
    trash: Mutex<Receiver<Trash>>,
    shared: Arc<Shared>,
    state: Mutex<State>,
    audio: Option<AudioThread>,
}

fn clamp_volume(volume: f32) -> f32 {
    if volume.is_finite() {
        volume.clamp(0.0, Track::MAX_VOLUME)
    } else {
        1.0
    }
}

fn ensure_unique(ids: impl Iterator<Item = u64> + Clone) -> Result<()> {
    for (i, id) in ids.clone().enumerate() {
        if ids.clone().take(i).any(|earlier| earlier == id) {
            return Err(AudioError::DuplicateTrack(id));
        }
    }
    Ok(())
}

fn clean_offset(offset: f64) -> f64 {
    if offset.is_finite() {
        offset
    } else {
        0.0
    }
}

impl Player {
    /// Opens the default output device. Fails with `NoOutputDevice` when there is none.
    pub fn new() -> Result<Self> {
        let (ready_tx, ready_rx) = mpsc::channel();
        let (engine_tx, engine_rx) = mpsc::channel::<Engine>();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let handle = thread::Builder::new().name("fretscribe-audio".to_owned()).spawn(move || audio_thread(ready_tx, engine_rx, stop_rx))?;

        let rate = match ready_rx.recv() {
            Ok(Ok(rate)) => rate,
            Ok(Err(e)) => {
                let _ = handle.join();
                return Err(e);
            }
            Err(_) => return Err(AudioError::Output("the audio thread terminated".to_owned())),
        };
        let (mut player, engine) = Self::build(rate);
        if engine_tx.send(engine).is_err() {
            return Err(AudioError::Output("the audio thread terminated".to_owned()));
        }
        player.audio = Some(AudioThread { stop: Some(stop_tx), handle: Some(handle) });
        Ok(player)
    }

    fn build(rate: u32) -> (Self, Engine) {
        let (tx, rx) = mpsc::channel();
        let (trash_tx, trash) = mpsc::sync_channel(16);
        let shared = Shared::new();
        let engine = Engine::new(rate, rx, trash_tx, Arc::clone(&shared));
        let player = Self { rate, tx, trash: Mutex::new(trash), shared, state: Mutex::new(State::default()), audio: None };
        (player, engine)
    }

    fn send(&self, command: Command) {
        self.collect();
        let _ = self.tx.send(command);
    }

    fn collect(&self) {
        if let Ok(trash) = self.trash.try_lock() {
            trash.try_iter().for_each(drop);
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The rate `PreparedAudio::new` must be given, so a worker thread can prepare without
    /// holding the player.
    pub fn output_rate(&self) -> u32 {
        self.rate
    }

    /// Replaces the whole mix with already prepared tracks. Cheap enough for any thread: resample
    /// with `PreparedAudio::new` on a worker first. Tracks that disappear are cut off without a fade;
    /// surviving ones keep their gain state.
    pub fn set_prepared_tracks(&self, tracks: Vec<PreparedTrack>) -> Result<()> {
        ensure_unique(tracks.iter().map(|t| t.id))?;
        if let Some(track) = tracks.iter().find(|t| t.audio.sample_rate() != self.rate) {
            return Err(AudioError::RateMismatch { expected: self.rate, found: track.audio.sample_rate() });
        }
        let state = self.state();
        self.install(state, tracks);
        Ok(())
    }

    fn install(&self, mut state: MutexGuard<'_, State>, tracks: Vec<PreparedTrack>) {
        let mut states = Vec::with_capacity(tracks.len());
        let mut infos = Vec::with_capacity(tracks.len());
        for track in tracks {
            let offset = clean_offset(track.offset_sec);
            infos.push(TrackInfo { id: track.id, duration_sec: track.audio.duration_sec(), offset_sec: offset });
            states.push(TrackState::new(track.id, Arc::clone(track.audio.shared()), offset, clamp_volume(track.volume), track.muted, track.solo, self.rate));
        }
        state.tracks = infos;
        drop(state);
        self.send(Command::SetTracks(states));
    }

    /// End of the latest track, in project time.
    pub fn duration_sec(&self) -> f64 {
        self.state().tracks.iter().map(|t| t.offset_sec + t.duration_sec).fold(0.0, f64::max)
    }

    pub fn play(&self) {
        if self.duration_sec() > 0.0 {
            self.shared.playing.store(true, Ordering::Release);
        }
        self.send(Command::Play);
    }

    pub fn pause(&self) {
        self.shared.playing.store(false, Ordering::Release);
        self.send(Command::Pause);
    }

    /// Pauses and returns to the region start (or the beginning without a region).
    pub fn stop(&self) {
        self.shared.playing.store(false, Ordering::Release);
        self.send(Command::Stop);
    }

    pub fn seek(&self, sec: f64) {
        if sec.is_finite() {
            self.send(Command::Seek(sec));
        }
    }

    /// Also frees what the audio thread replaced, as the app asks every frame.
    pub fn is_playing(&self) -> bool {
        self.collect();
        self.shared.playing.load(Ordering::Acquire)
    }

    /// Project time of the audio block most recently produced; it runs ahead of what the speakers
    /// emit by the device buffer, which the output API does not report.
    pub fn position_sec(&self) -> f64 {
        self.shared.position_sec()
    }

    pub fn set_volume(&self, volume: f32) {
        self.send(Command::SetVolume(clamp_volume(volume)));
    }

    /// Project-time region `(start, end)`. Regions shorter than 20 ms are stretched to that.
    pub fn set_region(&self, region: Option<(f64, f64)>) {
        self.send(Command::SetRegion(region));
    }

    pub fn set_loop(&self, looping: bool) {
        self.send(Command::SetLoop(looping));
    }

    /// Clamped to `[MIN_SPEED, MAX_SPEED]`; non-finite values are ignored.
    pub fn set_playback_speed(&self, speed: f32) {
        if speed.is_finite() {
            self.send(Command::SetSpeed(speed.clamp(MIN_SPEED, MAX_SPEED)));
        }
    }

    pub fn set_speed_mode(&self, mode: SpeedMode) {
        self.send(Command::SetSpeedMode(mode));
    }

    pub fn set_track_volume(&self, id: u64, volume: f32) {
        self.send(Command::TrackVolume(id, clamp_volume(volume)));
    }

    pub fn set_track_mute(&self, id: u64, muted: bool) {
        self.send(Command::TrackMute(id, muted));
    }

    pub fn set_track_solo(&self, id: u64, solo: bool) {
        self.send(Command::TrackSolo(id, solo));
    }

    /// While playing, the track dips to silence for about 20 ms around the change.
    pub fn set_track_offset(&self, id: u64, offset_sec: f64) {
        let offset = clean_offset(offset_sec);
        if let Some(info) = self.state().tracks.iter_mut().find(|t| t.id == id) {
            info.offset_sec = offset;
        }
        self.send(Command::TrackOffset(id, offset));
    }

    /// The transcription as one extra synth channel, independent of the tracks' mute and solo.
    /// Times are in project time; `mix` is its level.
    pub fn set_performance(&self, notes: Vec<PlayedNote>, mix: f32) {
        let mix = if mix.is_finite() { mix.clamp(0.0, 2.0) } else { 0.0 };
        self.send(Command::SetPerformance(synth::prepare(notes), mix));
    }

    /// The synth's instrument by name (unknown: the first); ringing notes finish with their own
    /// string settings.
    pub fn set_instrument(&self, name: &str) {
        let index = {
            let mut state = self.state();
            state.instrument = name.to_owned();
            state.sound.index_of(name)
        };
        self.send(Command::SetInstrument(index));
    }

    /// Replaces every synth sound, keeping the instrument's name.
    pub fn set_sound_set(&self, sound: Arc<SoundSet>) {
        let sound = Arc::new(sound.resolve());
        let index = {
            let mut state = self.state();
            state.sound = Arc::clone(&sound);
            sound.index_of(&state.instrument)
        };
        self.send(Command::SetSound(sound, index));
    }

    /// Tuning used by the note overlay, normally the project's reference pitch.
    pub fn set_reference_pitch(&self, pitch: PitchRef) {
        let band = {
            let mut state = self.state();
            state.focus.pitch = pitch;
            state.focus.band()
        };
        self.send(Command::SetReference(pitch));
        self.send(Command::SetFocusBand(band));
    }

    /// Switches the guitar focus filter on or off, click-free. It acts on the sum of the audio
    /// tracks, never on the note overlay.
    pub fn set_guitar_focus(&self, enabled: bool) {
        self.send(Command::SetFocus(enabled));
    }

    /// 0.0 leaves the mix untouched, 1.0 cuts about 24 dB outside the guitar's range. Clamped to
    /// that range; non-finite values are ignored.
    pub fn set_guitar_focus_strength(&self, strength: f32) {
        if strength.is_finite() {
            self.send(Command::SetFocusStrength(strength.clamp(0.0, 1.0)));
        }
    }

    /// The tuning and capo the focus band is derived from (with the reference pitch from
    /// `set_reference_pitch`). Defaults: standard tuning, no capo, A4 = 440 Hz.
    pub fn set_focus_context(&self, tuning: &Tuning, capo: u8) {
        let band = {
            let mut state = self.state();
            state.focus.tuning = tuning.clone();
            state.focus.capo = capo;
            state.focus.band()
        };
        self.send(Command::SetFocusBand(band));
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.shutdown.store(true, Ordering::Release);
        if let Some(mut audio) = self.audio.take() {
            drop(audio.stop.take());
            if let Some(handle) = audio.handle.take() {
                let _ = handle.join();
            }
        }
    }
}

/// Logs occurrences 1, 2, 4, 8... so repeated underruns cannot flood the log.
fn stream_error_logger() -> impl FnMut(cpal::Error) + Clone + Send + 'static {
    let (mut underruns, mut others) = (0u64, 0u64);
    move |e| {
        let count = if e.kind() == cpal::ErrorKind::Xrun { &mut underruns } else { &mut others };
        *count += 1;
        if count.is_power_of_two() {
            log::error!("audio stream error ({count} so far): {e}");
        }
    }
}

/// rodio's own messages leave out the cause.
fn output_error(e: DeviceSinkError) -> AudioError {
    AudioError::Output(match e.source() {
        Some(cause) => format!("{e}: {cause}"),
        None => e.to_string(),
    })
}

fn open_output() -> Result<MixerDeviceSink> {
    let device = cpal::default_host().default_output_device().ok_or(AudioError::NoOutputDevice)?;
    let mut sink = DeviceSinkBuilder::from_device(device)
        .map_err(output_error)?
        // rodio would fix about 50 ms, delaying the sound further behind `position_sec`.
        .with_buffer_size(cpal::BufferSize::Default)
        .with_error_callback(stream_error_logger())
        .open_sink_or_fallback()
        .map_err(output_error)?;
    sink.log_on_drop(false);
    Ok(sink)
}

/// The output stream is not `Send` on every platform, so one thread owns it for its whole life.
fn audio_thread(ready: Sender<Result<u32>>, engine: Receiver<Engine>, stop: Receiver<()>) {
    let sink = match open_output() {
        Ok(sink) => sink,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    // A fallback configuration may not use the device's default rate.
    let rate = sink.config().sample_rate();
    if ready.send(Ok(rate.get())).is_err() {
        return;
    }
    let Ok(engine) = engine.recv() else {
        return;
    };
    sink.mixer().add(EngineSource::new(engine, rate));
    let _ = stop.recv();
}

struct EngineSource {
    engine: Engine,
    block: Vec<f32>,
    next: usize,
    rate: SampleRate,
}

impl EngineSource {
    fn new(engine: Engine, rate: SampleRate) -> Self {
        Self { engine, block: vec![0.0; 2 * BLOCK_FRAMES], next: 2 * BLOCK_FRAMES, rate }
    }
}

impl Iterator for EngineSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.next >= self.block.len() {
            if self.engine.shutdown_requested() {
                return None;
            }
            self.engine.render_block(&mut self.block);
            self.next = 0;
        }
        let sample = self.block[self.next];
        self.next += 1;
        Some(sample)
    }
}

impl Source for EngineSource {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> ChannelCount {
        nz!(2)
    }

    fn sample_rate(&self) -> SampleRate {
        self.rate
    }

    fn total_duration(&self) -> Option<std::time::Duration> {
        None
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/audio/player.rs"]
mod tests;

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/audio/player_support.rs"]
mod test_support;
