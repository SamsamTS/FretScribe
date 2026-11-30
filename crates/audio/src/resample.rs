use std::sync::Arc;

use rubato::audioadapter::Adapter;
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Resampler, WindowFunction};

use crate::decode::DecodedAudio;
use crate::error::{AudioError, Result};

const CHUNK_FRAMES: usize = 1024;

/// Stereo, interleaved, at the output sample rate. Mono is duplicated; with more than two
/// channels only the first two are kept.
pub(crate) struct Prepared {
    samples: Vec<f32>,
}

/// A decoded file made ready for playback at one output rate. Preparing is the expensive part of
/// loading (resampling), so do it on a worker thread; the handle is cheap to clone and to hand to
/// the player.
#[derive(Clone)]
pub struct PreparedAudio {
    inner: Arc<Prepared>,
    rate: u32,
}

impl std::fmt::Debug for PreparedAudio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedAudio")
            .field("sample_rate", &self.rate)
            .field("frames", &self.frames())
            .finish()
    }
}

impl PreparedAudio {
    /// `output_rate` must be the player's `sample_rate()`.
    pub fn new(audio: &DecodedAudio, output_rate: u32) -> Result<Self> {
        Ok(Self {
            inner: Arc::new(Prepared::from_decoded(audio, output_rate)?),
            rate: output_rate,
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    pub fn frames(&self) -> usize {
        self.inner.frames()
    }

    pub fn duration_sec(&self) -> f64 {
        self.frames() as f64 / f64::from(self.rate)
    }

    pub(crate) fn shared(&self) -> &Arc<Prepared> {
        &self.inner
    }
}

impl Prepared {
    pub fn from_decoded(audio: &DecodedAudio, rate: u32) -> Result<Self> {
        let samples = if audio.sample_rate == rate {
            to_stereo(audio)
        } else {
            resample_to_stereo(audio, rate)?
        };
        Ok(Self { samples })
    }
    pub fn frames(&self) -> usize {
        self.samples.len() / 2
    }

    pub fn frame(&self, index: i64) -> [f32; 2] {
        match usize::try_from(index) {
            Ok(i) if i < self.frames() => [self.samples[2 * i], self.samples[2 * i + 1]],
            _ => [0.0; 2],
        }
    }

    /// Copies from frame `start` (may be negative or past the end); outside the audio is silence.
    pub fn fill(&self, start: i64, out: &mut [f32]) {
        out.fill(0.0);
        let want = (out.len() / 2) as i64;
        let from = start.max(0);
        let to = (start + want).min(self.frames() as i64);
        if from >= to {
            return;
        }
        let src = &self.samples[2 * from as usize..2 * to as usize];
        let dst = 2 * (from - start) as usize;
        out[dst..dst + src.len()].copy_from_slice(src);
    }

    /// Catmull-Rom interpolation; exact at integer positions.
    pub fn cubic(&self, pos: f64) -> [f32; 2] {
        let floor = pos.floor();
        let t = (pos - floor) as f32;
        let i = floor as i64;
        if t == 0.0 {
            return self.frame(i);
        }
        let (p0, p1, p2, p3) = (
            self.frame(i - 1),
            self.frame(i),
            self.frame(i + 1),
            self.frame(i + 2),
        );
        let mut out = [0.0; 2];
        for c in 0..2 {
            let (a, b, cc, d) = (p0[c], p1[c], p2[c], p3[c]);
            out[c] = 0.5
                * (2.0 * b
                    + (cc - a) * t
                    + (2.0 * a - 5.0 * b + 4.0 * cc - d) * t * t
                    + (3.0 * b - a - 3.0 * cc + d) * t * t * t);
        }
        out
    }
}

/// One allocation, one pass; stereo input is a plain copy.
fn to_stereo(audio: &DecodedAudio) -> Vec<f32> {
    let width = usize::from(audio.channels);
    if width == 2 {
        return audio.interleaved.clone();
    }
    let right = width.min(2) - 1;
    let mut out = vec![0.0; 2 * audio.frames()];
    for (dst, src) in out.chunks_exact_mut(2).zip(audio.interleaved.chunks_exact(width)) {
        dst[0] = src[0];
        dst[1] = src[right];
    }
    out
}

fn resample_err(e: impl std::fmt::Display) -> AudioError {
    AudioError::Resample(e.to_string())
}

/// The first two channels of interleaved audio (mono duplicated), read in place.
struct StereoView<'a> {
    interleaved: &'a [f32],
    width: usize,
}

// SAFETY: the only access is bounds-checked indexing.
unsafe impl Adapter<f32> for StereoView<'_> {
    unsafe fn read_sample_unchecked(&self, channel: usize, frame: usize) -> f32 {
        self.interleaved[frame * self.width + channel.min(self.width - 1)]
    }

    fn channels(&self) -> usize {
        2
    }

    fn frames(&self) -> usize {
        self.interleaved.len() / self.width
    }
}

/// The only large allocation is the interleaved result.
fn resample_to_stereo(audio: &DecodedAudio, to: u32) -> Result<Vec<f32>> {
    let input = StereoView {
        interleaved: &audio.interleaved,
        width: usize::from(audio.channels),
    };
    let frames = audio.frames();
    let mut resampler = Fft::<f32>::new_custom(
        audio.sample_rate as usize,
        to as usize,
        CHUNK_FRAMES,
        2,
        2,
        WindowFunction::BlackmanHarris2,
        FixedSync::Input,
    )
    .map_err(resample_err)?;
    let capacity = resampler.process_all_needed_output_len(frames);
    let mut out = vec![0.0; 2 * capacity];
    let mut output = InterleavedSlice::new_mut(&mut out, 2, capacity).map_err(resample_err)?;
    resampler
        .process_all_into_buffer(&input, &mut output, frames, None)
        .map_err(resample_err)?;
    // rubato rounds the length up; the contract is the nearest frame.
    let expected = (frames as f64 * f64::from(to) / f64::from(audio.sample_rate)).round() as usize;
    out.truncate(2 * expected);
    Ok(out)
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/audio/resample.rs"]
mod tests;

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/audio/resample_support.rs"]
mod test_support;

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/audio/deps_capture.rs"]
mod deps_capture;
