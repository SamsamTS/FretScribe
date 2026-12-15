//! Per-beat chords and keys with confidence, and the measure boundaries they suggest.
//!
//! 1. `beats`: dynamic programming over beat times on the onset envelope (full plus low band). The
//!    state is (frame, last interval), so the tempo may move freely but by at most
//!    `max_tempo_change` from one beat to the next. One path per start-tempo candidate; the one that
//!    best explains the onsets wins.
//! 2. `tonal`: a semitone-resolution constant-Q pass, offset by the reference pitch, folded per beat
//!    into a chroma (and a bass chroma). Keys (profile correlation over a beat window) then chords
//!    (harmonic templates, diatonic chords cheaper to reach) are smoothed by the same sticky HMM;
//!    confidences are forward-backward posteriors.
//! 3. `bars`: per meter, Viterbi over the position in the bar, rewarding downbeats that carry a
//!    chord change, a low-band onset or the tonic. Phase jumps are expensive, so pickups and dropped
//!    beats are absorbed.
//! 4. `barline`: with that meter (or the one asked for), the beats are found again as whole bars,
//!    led by the changes of bass note, and steps 2 and 3 redone on them. This settles the tempo
//!    where single beats drift onto subdivisions.
//! 5. The keys reported are then told per bar, mainly by its confident chords (`tonal::key_bars`).

mod barline;
mod bars;
mod beats;
mod tonal;

use fretscribe_core::{cents_of, PitchRef, TimeSignature};
pub use fretscribe_core::{chord_label, key_label, Chord, Key, Quality};

use crate::beatfit::{combine_envelopes, onset_envelope, onset_envelope_band, EnvelopeInput, OnsetEnvelope};
use crate::pitchref::{estimate_reference, PitchRefOptions};

const LOW_BAND_HZ: (f32, f32) = (30.0, 180.0);
const LOW_WEIGHT: f32 = 0.5;
const DEFAULT_RANGE: (f64, f64) = (40.0, 200.0);
/// How far beats may stray from `HarmonyOptions::bpm_hint`, as a share of it.
pub const BPM_TOLERANCE: f64 = 0.03;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum MeterHint {
    /// Tries 2/4, 3/4, 4/4 and 6/8.
    #[default]
    Auto,
    Fixed(TimeSignature),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum TempoHint {
    /// 40..200 BPM.
    #[default]
    Auto,
    /// The tempo of a song that holds it: beats stay within `BPM_TOLERANCE` of it (or of its half or
    /// double when that is what is given).
    Steady(f64),
    /// Slowest and fastest BPM of a changing tempo.
    Range(f64, f64),
}

/// What a field reading a `TempoHint` shows.
pub const TEMPO_PLACEHOLDER: &str = "auto, 120 or 55-72";
pub const TEMPO_TIP: &str = "One number if the tempo is steady, e.g. 120.\nSlowest-fastest if it changes, e.g. 55-72.\nEmpty: automatic.";

/// `120` is steady, `55-72` a range, empty is automatic.
impl std::str::FromStr for TempoHint {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let number = |s: &str| s.trim().parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0).ok_or("a BPM (120) or a range (55-72)");
        if text.trim().is_empty() {
            return Ok(Self::Auto);
        }
        match text.split_once('-') {
            Some((a, b)) => number(a).and_then(|a| number(b).map(|b| Self::Range(a.min(b), a.max(b)))),
            None => number(text).map(Self::Steady),
        }
    }
}

#[derive(Clone, Debug)]
pub struct HarmonyOptions {
    pub tempo: TempoHint,
    /// Largest relative change between consecutive beat intervals.
    pub max_tempo_change: f64,
    pub meter: MeterHint,
    /// Where the first measure starts, when the user knows: no measure is found before it.
    pub first_downbeat: Option<f64>,
    /// Further places the user knows a measure starts at, anywhere in the song.
    pub barlines: Vec<f64>,
    /// `None`: estimated.
    pub pitch_ref: Option<PitchRef>,
    pub region: Option<(f64, f64)>,
    pub key_window_beats: u32,
}

impl Default for HarmonyOptions {
    fn default() -> Self {
        Self {
            tempo: TempoHint::Auto,
            max_tempo_change: 0.06,
            meter: MeterHint::Auto,
            first_downbeat: None,
            barlines: Vec::new(),
            pitch_ref: None,
            region: None,
            key_window_beats: 16,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BeatHarmony {
    pub time_sec: f64,
    pub chord: Option<Chord>,
    pub chord_confidence: f32,
    pub key: Key,
    pub key_confidence: f32,
    /// The next best chords by posterior.
    pub alternatives: [(Chord, f32); 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Downbeat {
    pub beat_index: usize,
    pub time_sec: f64,
    pub confidence: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeterCandidate {
    pub sig: TimeSignature,
    pub confidence: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HarmonyResult {
    /// `(sec, local bpm)` per beat. In 6/8 the beat is the dotted quarter.
    pub tempo_curve: Vec<(f64, f64)>,
    pub tempo_hint_matched: bool,
    /// The other plausible start tempo (half, double...), when there was one.
    pub alternative_bpm: Option<f64>,
    pub beats: Vec<BeatHarmony>,
    pub downbeats: Vec<Downbeat>,
    /// Best first.
    pub meter: Vec<MeterCandidate>,
    /// Chord-change probability at the beats, on the onset hop grid, for `combine_envelopes`.
    pub change_envelope: OnsetEnvelope,
    pub reference_cents: f32,
}

/// The key of each bar (starting at the beats `bar_starts`) and the beats' times.
fn finish(mut tonal: tonal::Tonal, times: &[f64], bar_starts: &[usize], origin: f64) -> Vec<BeatHarmony> {
    tonal::key_bars(&mut tonal, bar_starts);
    for (beat, t) in tonal.beats.iter_mut().zip(times) {
        beat.time_sec = t + origin;
    }
    tonal.beats
}

/// Chords and keys on beats that are known: `beats` in ascending order and the indices of those that
/// start a bar. One result per beat.
pub fn analyse_chords(mono: &[f32], sample_rate: u32, beats: &[f64], bar_starts: &[usize], pitch_ref: PitchRef, key_window_beats: u32) -> Vec<BeatHarmony> {
    if sample_rate == 0 || mono.len() < sample_rate as usize || beats.len() < 2 {
        return Vec::new();
    }
    let spec = tonal::spectrogram(mono, sample_rate, cents_of(&pitch_ref));
    finish(tonal::analyse(&spec, beats, key_window_beats as usize), beats, bar_starts, 0.0)
}

pub fn analyse_harmony(mono: &[f32], sample_rate: u32, opts: &HarmonyOptions) -> HarmonyResult {
    let steady = match opts.tempo {
        TempoHint::Steady(bpm) if bpm.is_finite() && bpm > 0.0 => Some(bpm),
        _ => None,
    };
    let mut result = HarmonyResult { tempo_hint_matched: steady.is_none(), ..Default::default() };
    let rate = f64::from(sample_rate);
    let (start, end) = opts.region.unwrap_or((0.0, f64::INFINITY));
    let first = ((start.max(0.0) * rate) as usize).min(mono.len());
    let last = ((end.max(0.0) * rate) as usize).clamp(first, mono.len());
    let audio = &mono[first..last];
    let origin = first as f64 / rate.max(1.0);
    if sample_rate == 0 || audio.len() < sample_rate as usize {
        return result;
    }

    let full = onset_envelope(audio, sample_rate);
    let low = onset_envelope_band(audio, sample_rate, LOW_BAND_HZ);
    let input = |env: &OnsetEnvelope, weight| EnvelopeInput { env: env.clone(), offset_sec: 0.0, weight };
    let onsets = combine_envelopes(&[input(&full, 1.0), input(&low, LOW_WEIGHT)]);
    let range = match (opts.tempo, steady) {
        (TempoHint::Range(slow, fast), _) => (slow, fast),
        (_, Some(bpm)) => (bpm / (1.0 + BPM_TOLERANCE), bpm * (1.0 + BPM_TOLERANCE)),
        _ => DEFAULT_RANGE,
    };
    let Some(tracked) = beats::track(&onsets, range, opts.max_tempo_change) else {
        return result;
    };
    result.alternative_bpm = tracked.alternative_bpm;
    result.tempo_hint_matched = steady.is_none_or(|bpm| beats::confirms(&onsets, bpm));
    result.reference_cents = match opts.pitch_ref {
        Some(reference) => cents_of(&reference),
        None => estimate_reference(audio, sample_rate, None, PitchRefOptions::default()).cents,
    };

    let spec = tonal::spectrogram(audio, sample_rate, result.reference_cents);
    let key_window = opts.key_window_beats as usize;
    let mut times = tracked.beats;
    let mut tonal = tonal::analyse(&spec, &times, key_window);
    let bars = bars::find(&times, &tonal, &onsets, &low, opts.meter);
    result.meter = bars.meter;
    let mut downbeats = bars.downbeats;

    // With the meter known, find the beats again as whole bars.
    if let Some(best) = result.meter.first() {
        let per_bar = bars::beats_per_bar(best.sig);
        let grid = barline::Grid::new(audio, sample_rate, &onsets, result.reference_cents);
        let first = opts.first_downbeat.map(|t| t - origin);
        let pins: Vec<f64> = opts.barlines.iter().map(|t| t - origin).collect();
        if let Some(lines) = grid.barlines(per_bar, range, first, &pins) {
            let span = (times[0], times[times.len() - 1]);
            let (mut found, starts) = beats::from_barlines(&onsets, &lines, per_bar, span);
            // The user's points are exact: no snapping to an onset.
            for &set in first.iter().chain(&pins) {
                let near = starts.iter().copied().min_by(|&a, &b| (found[a] - set).abs().total_cmp(&(found[b] - set).abs()));
                if let Some(i) = near.filter(|&i| (found[i] - set).abs() <= 2.0 * barline::PIN_SEC) {
                    found[i] = set;
                }
            }
            times = found;
            tonal = tonal::analyse(&spec, &times, key_window);
            downbeats = bars::rate(&bars::evidence(&times, &tonal, &low), per_bar, &starts);
        }
    }
    result.tempo_curve = beats::tempo_curve(&times).into_iter().zip(&times).map(|(bpm, t)| (t + origin, bpm)).collect();
    result.downbeats = downbeats
        .into_iter()
        .map(|(beat_index, confidence)| Downbeat { beat_index, time_sec: times[beat_index] + origin, confidence })
        .collect();

    let mut change = vec![0.0; ((origin + audio.len() as f64 / rate) / onsets.hop_sec) as usize + 1];
    for (t, &p) in times.iter().zip(&tonal.change) {
        if let Some(v) = change.get_mut(((t + origin) / onsets.hop_sec).round() as usize) {
            *v = p;
        }
    }
    result.change_envelope = OnsetEnvelope { values: change, hop_sec: onsets.hop_sec };
    let bar_starts: Vec<usize> = result.downbeats.iter().map(|d| d.beat_index).collect();
    result.beats = finish(tonal, &times, &bar_starts, origin);
    result
}
