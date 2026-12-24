//! Plucked-string (Karplus-Strong) voices driven by project time, into a simple amp.
//!
//! Each voice is a ring buffer read at a fractional delay (cubic Lagrange, so the delay can move
//! while the string rings) and closed by a weighted two-point averager. The interpolated delay plus
//! the averager's phase delay equals `rate / freq`, which keeps the pitch in tune with the recording.
//! The amp (soft clipping, then a two-pole tone filter) acts on the sum of the voices.

use std::f32::consts::TAU;
use std::sync::Arc;

use fretscribe_core::perform::{value_at, Articulation, Attack, PlayedNote};
use fretscribe_core::{midi_to_freq, PitchRef};

use crate::sound::{param_index, Art, Resolved, SoundSet, AMPS, OPEN_CUTOFF_HZ, TONES};

const MAX_VOICES: usize = 24;
const MIN_NOTE_SEC: f64 = 0.03;
const MIN_FREQ_HZ: f32 = 20.0;
const NOISE_SEED: u32 = 0x9E37_79B9;
/// Samples between two evaluations of a pitch curve; the delay is linear in between.
const CONTROL_SAMPLES: usize = 16;
const FULL_VELOCITY: f32 = 100.0;
/// Time constant of the amp's parameter changes, so a preset switch does not click.
const AMP_SMOOTH_SEC: f32 = 0.005;

macro_rules! tone_index {
    ($($name:ident $id:ident),*) => { $(const $name: usize = param_index(stringify!($id));)* };
}
tone_index!(SUSTAIN sustain, DAMPING damping, BRIGHTNESS brightness, EXCITATION excitation, GAIN gain, RELEASE release, PICK_POSITION pick_position,
    CLICK_LEVEL click_level, CLICK_DECAY click_decay, CLICK_BRIGHTNESS click_brightness, NOISE_HIT noise_hit, NOISE_BRIGHTNESS noise_brightness,
    STIFFNESS stiffness, PITCH_ENV pitch_env, PITCH_ENV_TIME pitch_env_time);

macro_rules! amp_index {
    ($($name:ident $id:ident),*) => { $(const $name: usize = param_index(stringify!($id)) - TONES;)* };
}
amp_index!(DRIVE drive, CUTOFF cutoff, LEVEL level, LOW_GAIN body_low_gain, LOW_FREQ body_low_freq, PEAK_GAIN body_peak_gain, PEAK_FREQ body_peak_freq, PEAK_Q body_peak_q);

/// A second-order section (RBJ cookbook), transposed direct form II.
#[derive(Clone, Copy, Default)]
struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    z: [f32; 2],
}

impl Biquad {
    /// A low shelf (slope 1), or a peak of width `q`.
    fn design(&mut self, rate: f32, freq: f32, db: f32, q: Option<f32>) {
        let w = TAU * freq.min(rate * 0.45) / rate;
        let (sin, cos) = w.sin_cos();
        let g = 10f32.powf(db / 40.0);
        let (b, a) = match q {
            Some(q) => {
                let al = sin / (2.0 * q);
                ([1.0 + al * g, -2.0 * cos, 1.0 - al * g], [1.0 + al / g, -2.0 * cos, 1.0 - al / g])
            }
            None => {
                let k = 2.0 * g.sqrt() * sin / std::f32::consts::SQRT_2;
                let (p, m) = (g + 1.0, g - 1.0);
                ([g * (p - m * cos + k), 2.0 * g * (m - p * cos), g * (p - m * cos - k)], [p + m * cos + k, -2.0 * (m + p * cos), p + m * cos - k])
            }
        };
        self.b = b.map(|v| v / a[0]);
        self.a = [a[1] / a[0], a[2] / a[0]];
    }

    fn process(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.z[0];
        self.z = [self.b[1] * x - self.a[0] * y + self.z[1], self.b[2] * x - self.a[1] * y];
        y
    }
}

struct Amp {
    rate: f32,
    target: [f32; AMPS],
    smooth: f32,
    drive: f32,
    wet: f32,
    tone: f32,
    level: f32,
    z: [f32; 2],
    /// Low shelf and peak: their smoothed parameters and filters.
    body: [f32; AMPS],
    filters: [Biquad; 2],
}

impl Amp {
    fn new(rate: f32, target: [f32; AMPS]) -> Self {
        let smooth = 1.0 - (-1.0 / (AMP_SMOOTH_SEC * rate)).exp();
        let mut amp = Self { rate, target, smooth, drive: 0.0, wet: 0.0, tone: 1.0, level: 1.0, z: [0.0; 2], body: target, filters: [Biquad::default(); 2] };
        amp.snap();
        amp
    }

    /// `(wet, tone coefficient, level)`.
    fn targets(&self) -> (f32, f32, f32) {
        let cutoff = self.target[CUTOFF];
        let open = cutoff >= self.rate / 2.0 || cutoff >= OPEN_CUTOFF_HZ as f32;
        let tone = if open { 1.0 } else { 1.0 - (-TAU * cutoff / self.rate).exp() };
        (if self.target[DRIVE] > 0.0 { 1.0 } else { 0.0 }, tone, self.target[LEVEL])
    }

    fn snap(&mut self) {
        (self.wet, self.tone, self.level) = self.targets();
        self.drive = self.target[DRIVE];
        self.z = [0.0; 2];
        self.body = self.target;
        self.filters = [Biquad::default(); 2];
    }

    fn process(&mut self, out: &mut [f32]) {
        let (wet, tone, level) = self.targets();
        let drive = self.target[DRIVE];
        for block in out.chunks_mut(CONTROL_SAMPLES) {
            let glide = 1.0 - (1.0 - self.smooth).powi(block.len() as i32);
            for p in [LOW_GAIN, LOW_FREQ, PEAK_GAIN, PEAK_FREQ, PEAK_Q] {
                self.body[p] += glide * (self.target[p] - self.body[p]);
            }
            // A flat section is bypassed, so the default sound is untouched.
            let low = self.body[LOW_GAIN].abs() > 0.01;
            let peak = self.body[PEAK_GAIN].abs() > 0.01;
            if low {
                self.filters[0].design(self.rate, self.body[LOW_FREQ], self.body[LOW_GAIN], None);
            }
            if peak {
                self.filters[1].design(self.rate, self.body[PEAK_FREQ], self.body[PEAK_GAIN], Some(self.body[PEAK_Q]));
            }
            for sample in block {
                let k = self.smooth;
                self.wet += k * (wet - self.wet);
                self.tone += k * (tone - self.tone);
                if (tone - self.tone).abs() < 1e-4 {
                    self.tone = tone;
                }
                self.level += k * (level - self.level);
                // Fading to clean keeps the old drive while the wet share goes down.
                if drive > 0.0 {
                    self.drive += k * (drive - self.drive);
                }
                let mut x = *sample;
                if self.wet > 1e-4 {
                    x += self.wet * ((self.drive * x).tanh() - x);
                }
                for z in &mut self.z {
                    *z += self.tone * (x - *z);
                    // Fully open, the filter is exactly the input.
                    if self.tone >= 0.9999 {
                        *z = x;
                    }
                    x = *z;
                }
                if low {
                    x = self.filters[0].process(x);
                }
                if peak {
                    x = self.filters[1].process(x);
                }
                *sample = x * self.level;
            }
        }
    }
}

struct Voice {
    note: Option<Arc<PlayedNote>>,
    delay: Vec<f32>,
    write: usize,
    /// Interpolated part of the loop delay, in samples.
    length: f32,
    damping: f32,
    loss: f32,
    prev: f32,
    /// A dead hit: decaying low-passed noise instead of a string (state, gain per sample, pole).
    burst: Option<(u32, f32, f32)>,
    /// A plosive burst at the attack.
    click: Option<Click>,
    /// The stiffness allpass: coefficient (0 = none), last input and output.
    allpass: (f32, f32, f32),
    /// The attack's pitch offset in semitones, and its factor per control period.
    bend: (f32, f32),
    release_step: f32,
    gain: f32,
    env: f32,
    releasing: bool,
    started: u64,
    wait: usize,
}

#[derive(Clone, Copy)]
struct Click {
    noise: u32,
    decay: f32,
    pole: f32,
    low: f32,
    level: f32,
}

fn next_noise(state: &mut u32) -> f32 {
    let mut x = *state;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    x as f32 / u32::MAX as f32 * 2.0 - 1.0
}

/// Gain per step that reaches -60 dB after `steps` steps.
fn decay_per_step(steps: f32) -> f32 {
    10f32.powf(-3.0 / steps)
}

fn delay_length(rate: f32, pitch: &PitchRef, midi: f32, damping: f32, allpass: f32) -> f32 {
    let freq = midi_to_freq(midi, pitch).clamp(MIN_FREQ_HZ, rate / 6.0);
    let w = TAU * freq / rate;
    let mut length = rate / freq - (damping * w.sin()).atan2(1.0 - damping + damping * w.cos()) / w;
    if allpass != 0.0 {
        let (sin, cos) = w.sin_cos();
        let phase = (-sin).atan2(allpass + cos) - (-allpass * sin).atan2(1.0 + allpass * cos);
        length = (length + phase / w).max(2.0);
    }
    length
}

impl Voice {
    fn new(capacity: usize) -> Self {
        Self {
            note: None,
            delay: vec![0.0; capacity],
            write: 0,
            length: 2.0,
            damping: 0.0,
            loss: 0.0,
            prev: 0.0,
            burst: None,
            click: None,
            allpass: (0.0, 0.0, 0.0),
            bend: (0.0, 0.0),
            release_step: 0.0,
            gain: 0.0,
            env: 0.0,
            releasing: false,
            started: 0,
            wait: 0,
        }
    }

    fn string_sample(&mut self) -> f32 {
        let mask = self.delay.len() - 1;
        let whole = self.length as usize - 1;
        let f = self.length - whole as f32;
        let at = |k: usize| self.delay[(self.write + self.delay.len() - whole - k) & mask];
        let (a, b, c) = (f - 1.0, f - 2.0, f - 3.0);
        let x = at(0) * (-a * b * c / 6.0) + at(1) * (f * b * c / 2.0) - at(2) * (f * a * c / 2.0) + at(3) * (f * a * b / 6.0);
        let x = match &mut self.allpass {
            (a, x1, y1) if *a != 0.0 => {
                *y1 = *a * (x - *y1) + *x1;
                *x1 = x;
                *y1
            }
            _ => x,
        };
        let y = self.loss * ((1.0 - self.damping) * x + self.damping * self.prev);
        self.prev = x;
        self.delay[self.write] = y;
        self.write = (self.write + 1) & mask;
        y
    }

    /// `time_at` maps a sample index of `out` to project time.
    fn render(&mut self, out: &mut [f32], rate: f32, pitch: &PitchRef, time_at: impl Fn(usize) -> f64, release_at: usize) {
        let Some(note) = self.note.clone() else { return };
        let mut slope = 0.0;
        let wait = std::mem::take(&mut self.wait);
        for k in wait..out.len() {
            if self.burst.is_none() && (k - wait).is_multiple_of(CONTROL_SAMPLES) {
                if !note.pitch_curve.is_empty() || self.bend.0 != 0.0 {
                    let ahead = (k + CONTROL_SAMPLES).min(out.len());
                    self.bend.0 = if self.bend.0.abs() < 1e-3 { 0.0 } else { self.bend.0 * self.bend.1 };
                    let semis = value_at(&note.pitch_curve, time_at(ahead)) + self.bend.0;
                    let target = delay_length(rate, pitch, f32::from(note.midi) + semis, self.damping, self.allpass.0);
                    slope = (target - self.length) / (ahead - k) as f32;
                } else {
                    slope = 0.0;
                }
            }
            if k >= release_at {
                self.releasing = true;
            }
            if self.releasing {
                self.env -= self.release_step;
                if self.env <= 0.0 {
                    self.note = None;
                    return;
                }
            }
            self.length += slope;
            let y = match &mut self.burst {
                Some((noise, decay, pole)) => {
                    self.prev += *pole * (next_noise(noise) - self.prev);
                    self.gain *= *decay;
                    self.prev
                }
                None => self.string_sample(),
            };
            let y = match &mut self.click {
                Some(c) => {
                    c.low += c.pole * (next_noise(&mut c.noise) - c.low);
                    c.level *= c.decay;
                    y + c.low * c.level
                }
                None => y,
            };
            out[k] += y * self.env * self.gain;
        }
    }
}

/// Invalid entries are dropped; the rest is sorted by start time.
pub(crate) fn prepare(notes: impl IntoIterator<Item = PlayedNote>) -> Vec<Arc<PlayedNote>> {
    let mut notes: Vec<Arc<PlayedNote>> = notes
        .into_iter()
        .filter(|n| n.midi < 128 && n.start_sec.is_finite() && n.end_sec.is_finite())
        .map(|mut n| {
            n.end_sec = n.end_sec.max(n.start_sec + MIN_NOTE_SEC);
            Arc::new(n)
        })
        .collect();
    notes.sort_by(|a, b| a.start_sec.total_cmp(&b.start_sec));
    notes
}

pub struct NoteSynth {
    rate: f32,
    pitch: PitchRef,
    notes: Vec<Arc<PlayedNote>>,
    next: usize,
    voices: Vec<Voice>,
    amp: Amp,
    pub(crate) sound: Arc<Resolved>,
    pub(crate) instrument: usize,
    noise: u32,
    clock: u64,
}

impl NoteSynth {
    pub fn new(sample_rate: u32) -> Self {
        let rate = sample_rate as f32;
        let capacity = ((rate / MIN_FREQ_HZ) as usize + 8).next_power_of_two();
        let sound = Arc::new(SoundSet::default().resolve());
        let amp = Amp::new(rate, sound.instruments[0].amp);
        Self { sound, instrument: 0, rate, pitch: PitchRef::default(), notes: Vec::new(), next: 0, voices: (0..MAX_VOICES).map(|_| Voice::new(capacity)).collect(), amp, noise: NOISE_SEED, clock: 0 }
    }

    /// See `prepare` for what is kept.
    pub fn set_performance(&mut self, notes: impl IntoIterator<Item = PlayedNote>) {
        self.load(prepare(notes));
    }

    /// Takes a prepared performance without allocating or freeing, for the audio thread; returns the old one.
    pub(crate) fn load(&mut self, notes: Vec<Arc<PlayedNote>>) -> Vec<Arc<PlayedNote>> {
        std::mem::replace(&mut self.notes, notes)
    }

    /// String parameters apply from the next note, the amp glides over a few milliseconds.
    /// Unknown names are the first instrument.
    pub fn set_instrument(&mut self, name: &str) {
        self.select(self.sound.index_of(name));
    }

    pub fn set_sound(&mut self, sound: &SoundSet) {
        let name = self.sound.instruments[self.instrument].name.clone();
        let sound = Arc::new(sound.resolve());
        let instrument = sound.index_of(&name);
        self.load_sound(sound, instrument);
    }

    /// Without allocating or freeing, for the audio thread; returns the old tables.
    pub(crate) fn load_sound(&mut self, sound: Arc<Resolved>, instrument: usize) -> Arc<Resolved> {
        let old = std::mem::replace(&mut self.sound, sound);
        self.select(instrument);
        old
    }

    pub(crate) fn select(&mut self, instrument: usize) {
        self.instrument = if instrument < self.sound.instruments.len() { instrument } else { 0 };
        self.amp.target = self.sound.instruments[self.instrument].amp;
    }

    pub fn set_pitch_ref(&mut self, pitch: PitchRef) {
        self.pitch = pitch;
    }

    pub fn release_all(&mut self) {
        for voice in &mut self.voices {
            voice.releasing = true;
        }
    }

    /// Immediate silence, leaving no tail; for when the output is already faded out.
    pub fn reset(&mut self) {
        for voice in &mut self.voices {
            voice.note = None;
        }
        self.amp.snap();
    }

    /// Notes starting before `time_sec` are considered already played.
    pub fn seek(&mut self, time_sec: f64) {
        self.next = self.notes.partition_point(|n| n.start_sec < time_sec);
    }

    /// Writes the project-time window `[from, to)` to `out`, which spans the window and is zeroed.
    pub fn render(&mut self, from: f64, to: f64, out: &mut [f32]) {
        let n = out.len();
        if n == 0 {
            return;
        }
        let span = (to - from).max(0.0);
        let offset_of = |t: f64| -> usize {
            if span <= 0.0 {
                0
            } else {
                (((t - from) / span) * n as f64).clamp(0.0, n as f64) as usize
            }
        };

        while let Some(note) = self.notes.get(self.next).cloned() {
            if note.start_sec >= to {
                break;
            }
            self.next += 1;
            if note.start_sec >= from {
                let wait = offset_of(note.start_sec);
                self.trigger(note, wait);
            }
        }

        for voice in &mut self.voices {
            let Some(end) = voice.note.as_ref().map(|n| n.end_sec) else { continue };
            let release_at = if voice.releasing {
                0
            } else if end < to {
                offset_of(end).max(voice.wait)
            } else {
                usize::MAX
            };
            let time_at = |k: usize| from + span * k as f64 / n as f64;
            voice.render(out, self.rate, &self.pitch, time_at, release_at);
        }
        self.amp.process(out);
    }

    fn trigger(&mut self, note: Arc<PlayedNote>, wait: usize) {
        self.clock += 1;
        let slot = match self.voices.iter().position(|v| v.note.is_none()) {
            Some(i) => i,
            None => self.voices.iter().enumerate().min_by_key(|(_, v)| v.started).map_or(0, |(i, _)| i),
        };
        let kind = match note.kind {
            Articulation::Normal => (note.attack == Attack::Pick).then_some(Art::Normal),
            Articulation::Muted => Some(Art::PalmMute),
            Articulation::Dead => Some(Art::Dead),
            Articulation::Harmonic => Some(Art::NaturalHarmonic),
            Articulation::PinchHarmonic => Some(Art::PinchHarmonic),
            Articulation::Tap => Some(Art::Tap),
            Articulation::Slap => Some(Art::Slap),
            Articulation::Pop => Some(Art::Pop),
        };
        let attack = match note.attack {
            Attack::Pick => None,
            Attack::Hammer => Some(Art::HammerOn),
            Attack::PullOff => Some(Art::PullOff),
        };
        let arts = [kind, attack, note.grace.then_some(Art::Grace), note.ghost.then_some(Art::Ghost)];
        let tone = self.sound.instruments[self.instrument].tone(note.string, note.fret, arts.into_iter().flatten());
        let (damping, brightness, allpass) = (tone[DAMPING], tone[BRIGHTNESS], -tone[STIFFNESS]);
        let gain = f32::from(note.velocity) / FULL_VELOCITY * tone[GAIN];

        let bend = tone[PITCH_ENV] / 100.0;
        let midi = f32::from(note.midi) + value_at(&note.pitch_curve, note.start_sec);
        let freq = midi_to_freq(midi, &self.pitch).clamp(MIN_FREQ_HZ, self.rate / 6.0);
        let voice = &mut self.voices[slot];
        voice.length = delay_length(self.rate, &self.pitch, midi + bend, damping, allpass);
        voice.damping = damping;
        voice.allpass = (allpass, 0.0, 0.0);
        voice.bend = (bend, (-(CONTROL_SAMPLES as f32) / (tone[PITCH_ENV_TIME] * self.rate)).exp());
        voice.release_step = 1.0 / (tone[RELEASE] * self.rate);
        voice.loss = decay_per_step(freq * tone[SUSTAIN]).min(0.9999);

        // One period of excitation, repeated over the whole ring so a downward bend always has history.
        let period = ((self.rate / freq).round() as usize).clamp(2, voice.delay.len());
        let mut low = 0.0;
        for k in 0..period {
            low += brightness * (next_noise(&mut self.noise) - low);
            voice.delay[k] = low;
        }
        // Picking at a share of the string cancels its harmonics there: a comb on the excitation.
        let comb = (tone[PICK_POSITION] * period as f32).round() as usize;
        if comb > 0 && 2 * period <= voice.delay.len() {
            voice.delay.copy_within(..period, period);
            for k in 0..period {
                voice.delay[k] -= voice.delay[period + (k + period - comb) % period];
            }
        }
        let mean = voice.delay[..period].iter().sum::<f32>() / period as f32;
        let power = voice.delay[..period].iter().map(|s| (s - mean).powi(2)).sum::<f32>() / period as f32;
        let scale = tone[EXCITATION] / power.sqrt().max(1e-6);
        for sample in &mut voice.delay[..period] {
            *sample = (*sample - mean) * scale;
        }
        for k in period..voice.delay.len() {
            voice.delay[k] = voice.delay[k - period];
        }
        voice.write = 0;
        voice.prev = 0.0;
        voice.burst = (tone[NOISE_HIT] >= 0.5).then(|| (self.noise, decay_per_step(self.rate * tone[SUSTAIN]), tone[NOISE_BRIGHTNESS]));
        voice.click = (tone[CLICK_LEVEL] > 0.0).then(|| Click {
            noise: self.noise ^ 0xA5A5_A5A5,
            decay: decay_per_step(self.rate * tone[CLICK_DECAY]),
            pole: tone[CLICK_BRIGHTNESS],
            low: 0.0,
            level: tone[CLICK_LEVEL],
        });
        voice.gain = gain;
        voice.env = 1.0;
        voice.releasing = false;
        voice.started = self.clock;
        voice.wait = wait;
        voice.note = Some(note);
    }

    /// Offline rendering of a whole performance as a mono signal.
    pub fn render_offline(notes: &[PlayedNote], sound: &SoundSet, instrument: &str, sample_rate: u32, pitch: PitchRef, seconds: f64) -> Vec<f32> {
        const BLOCK: usize = 64;
        let mut synth = Self::new(sample_rate);
        synth.set_pitch_ref(pitch);
        synth.set_sound(sound);
        synth.set_instrument(instrument);
        synth.reset();
        synth.set_performance(notes.iter().cloned());
        let total = (seconds * f64::from(sample_rate)).round() as usize;
        let mut out = vec![0.0; total.div_ceil(BLOCK) * BLOCK];
        for (b, block) in out.chunks_mut(BLOCK).enumerate() {
            let from = (b * BLOCK) as f64 / f64::from(sample_rate);
            let to = ((b + 1) * BLOCK) as f64 / f64::from(sample_rate);
            synth.render(from, to, block);
        }
        out.truncate(total);
        out
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/audio/synth.rs"]
mod tests;
