//! Second pass, once the meter is known: dynamic programming over whole bars of evenly spaced beats.
//! The state is (barline, bar length). A bar scores the onsets under its beats, a barline scores a
//! change of bass note where the bass is struck, and the bar length may only change gradually.

use crate::beatfit::OnsetEnvelope;
use crate::{compute_spectrogram, SpectrogramParams};

use super::beats;
use super::tonal::{amplitude, DB_FLOOR};

const FRAMES_PER_SEC: f64 = 50.0;
/// C2..F#3.
const BASS_MIDI: (f32, f32) = (36.0, 54.0);
const BINS: u8 = 3;
/// Frames pooled on each side of a beat: hand-played beats are not exactly even.
const POOL: usize = 2;
/// Bass chroma compared before and after a barline, seconds.
const BEFORE_SEC: f64 = 0.5;
const AFTER_SEC: f64 = 0.7;
const ATTACK_FRAMES: usize = 4;
const BEAT_COST: f32 = 0.35;
const DOWN_WEIGHT: f32 = 1.0;
/// How much a bass change counts without any attack under it, against 1 with one.
const UNSTRUCK: f32 = 1.6;
const PLAIN_ONSET: f32 = 0.3;
/// Penalty of a relative bar-length change of `CHANGE_SPAN`, growing with its square.
const CHANGE_COST: f32 = 1.0;
const CHANGE_SPAN: f64 = 0.07;
const MAX_CHANGE: f64 = 0.2;
const PREFERRED_BPM: (f64, f64) = (45.0, 130.0);
const TEMPO_COST: f32 = 0.3;
const START_SEC: f64 = 6.0;
const START_COST: f32 = 4.0;
/// How far a barline may sit from the one the user set.
pub(super) const PIN_SEC: f64 = 0.1;
/// Penalty of a point of the user's that no barline falls on: only when no bars can reach it.
const PIN_COST: f32 = 100.0;
/// Share of `CHANGE_COST` for the bar that starts on such a point.
const PIN_CHANGE: f32 = 0.25;

/// Resamples to the bar grid, keeping the largest value around each point.
fn resample(values: &[f32], from_hop: f64, to_hop: f64, len: usize) -> Vec<f32> {
    (0..len)
        .map(|k| {
            let lo = (((k as f64 - 0.5) * to_hop / from_hop).ceil().max(0.0) as usize).min(values.len());
            let hi = (((k as f64 + 0.5) * to_hop / from_hop).ceil() as usize).clamp(lo, values.len());
            values[lo..hi].iter().copied().fold(0.0, f32::max)
        })
        .collect()
}

fn pool(values: &[f32]) -> Vec<f32> {
    (0..values.len()).map(|i| values[i.saturating_sub(POOL)..(i + POOL + 1).min(values.len())].iter().copied().fold(0.0, f32::max)).collect()
}

/// `(bass change, bass attack)` per grid frame.
fn bass(mono: &[f32], sample_rate: u32, hop: usize, cents: f32) -> (Vec<f32>, Vec<f32>) {
    let params = SpectrogramParams {
        q: 30.0,
        max_window_sec: 0.19,
        hop_size: hop,
        min_midi: BASS_MIDI.0 + cents / 100.0,
        max_midi: BASS_MIDI.1 + cents / 100.0 + 0.5,
        bins_per_semitone: BINS,
        db_floor: DB_FLOOR,
        ..Default::default()
    };
    let spec = compute_spectrogram(mono, sample_rate, &params);
    let notes = (BASS_MIDI.1 - BASS_MIDI.0) as usize + 1;
    let frames: Vec<Vec<f32>> = (0..spec.n_frames)
        .map(|t| (0..notes).map(|n| amplitude(spec.value((n * usize::from(BINS)).min(spec.n_rows - 1), t))).collect())
        .collect();

    let mut running = vec![[0.0_f32; 12]; frames.len() + 1];
    for (t, frame) in frames.iter().enumerate() {
        let mut sum = running[t];
        for (n, v) in frame.iter().enumerate() {
            sum[(BASS_MIDI.0 as usize + n) % 12] += v;
        }
        running[t + 1] = sum;
    }
    let chroma = |from: usize, to: usize| {
        let c: [f32; 12] = std::array::from_fn(|i| (running[to][i] - running[from][i]).max(0.0));
        let top = c.iter().copied().fold(0.0, f32::max).max(1e-9);
        c.map(|v| (20.0 * v / top).ln_1p())
    };
    let rate = f64::from(sample_rate) / hop as f64;
    let (before, after) = ((BEFORE_SEC * rate) as usize, (AFTER_SEC * rate) as usize);
    let change = (0..frames.len())
        .map(|t| {
            let (p, q) = (chroma(t.saturating_sub(before), t), chroma(t, (t + after).min(frames.len())));
            let dot = |a: &[f32; 12], b: &[f32; 12]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
            let norm = (dot(&p, &p) * dot(&q, &q)).sqrt();
            if norm > 0.0 {
                (1.0 - dot(&p, &q) / norm).max(0.0)
            } else {
                0.0
            }
        })
        .collect();

    let level = |v: f32| (200.0 * v).ln_1p();
    let attack: Vec<f32> = (0..frames.len())
        .map(|t| {
            let past = &frames[t.saturating_sub(ATTACK_FRAMES)];
            frames[t].iter().zip(past).map(|(&now, &then)| (level(now) - level(then)).max(0.0)).sum()
        })
        .collect();
    (change, attack)
}

pub(super) struct Grid {
    onset: Vec<f32>,
    down: Vec<f32>,
    hop_sec: f64,
}

impl Grid {
    pub(super) fn new(mono: &[f32], sample_rate: u32, onsets: &OnsetEnvelope, cents: f32) -> Self {
        let hop = (f64::from(sample_rate) / FRAMES_PER_SEC).round().max(1.0) as usize;
        let hop_sec = hop as f64 / f64::from(sample_rate);
        let (change, attack) = bass(mono, sample_rate, hop, cents);
        let len = change.len();
        let onset = pool(&resample(&beats::normalised(onsets), onsets.hop_sec, hop_sec, len));
        let attack = pool(&beats::normalised(&OnsetEnvelope { values: attack, hop_sec }));
        let mut down: Vec<f32> = (0..len)
            .map(|t| change[t] * (UNSTRUCK + (onset[t] + attack[t]) / 2.0) + PLAIN_ONSET * onset[t])
            .collect();
        let mut sorted = down.clone();
        sorted.sort_by(f32::total_cmp);
        let top = sorted.get(len * 95 / 100).copied().unwrap_or(0.0).max(1e-6);
        let mean = down.iter().sum::<f32>() / len.max(1) as f32;
        down.iter_mut().for_each(|v| *v = (*v - mean) / top);
        Self { onset, down, hop_sec }
    }

    /// Barline times for bars of `beats` beats at `range` BPM, or `None` when no bar fits.
    /// `first`: the first barline, when known; `pins`: other known ones.
    pub(super) fn barlines(&self, beats: usize, range: (f64, f64), hint: Option<f64>, first: Option<f64>, pins: &[f64]) -> Option<Vec<f64>> {
        let n = self.onset.len();
        let bar_frames = |bpm: f64| 60.0 * beats as f64 / (bpm * self.hop_sec);
        let lo = (bar_frames(range.1.min(400.0)) as usize).max(beats);
        let hi = bar_frames(range.0.max(20.0)).ceil() as usize;
        if lo > hi || n < 2 * lo {
            return None;
        }
        let width = hi - lo + 1;
        let span = MAX_CHANGE.ln_1p();
        let steps: Vec<Vec<(usize, f32)>> = (lo..=hi)
            .map(|l| {
                (lo..=hi)
                    .filter_map(|p| {
                        let ratio = (l as f64 / p as f64).ln().abs();
                        (ratio <= span || l.abs_diff(p) <= 1).then(|| (p - lo, CHANGE_COST * (ratio / CHANGE_SPAN).powi(2) as f32))
                    })
                    .collect()
            })
            .collect();
        // Per length: seconds, tempo penalty, penalty against the hint.
        let lengths: Vec<(f32, f32, f32)> = (lo..=hi)
            .map(|l| {
                let sec = l as f64 * self.hop_sec;
                let bpm = 60.0 * beats as f64 / sec;
                let outside = (PREFERRED_BPM.0 / bpm).log2().max((bpm / PREFERRED_BPM.1).log2()).max(0.0) as f32;
                let off = hint.map_or(0.0, |h| (bpm / h).log2().powi(2) as f32);
                (sec as f32, TEMPO_COST * sec as f32 * outside * outside, START_COST * off)
            })
            .collect();
        let offsets: Vec<Vec<usize>> =
            (lo..=hi).map(|l| (0..beats).map(|k| (l as f64 * k as f64 / beats as f64).round() as usize).collect()).collect();

        let frame = |sec: f64| (sec.max(0.0) / self.hop_sec).round() as usize;
        let first_frames = first.map(|t| frame(t - PIN_SEC)..=frame(t + PIN_SEC));
        let (pins, near): (Vec<usize>, usize) = (pins.iter().map(|&t| frame(t)).collect(), frame(PIN_SEC));
        // Cost of the pins lying strictly between `from` and `to`.
        let missed = |from: usize, to: usize| PIN_COST * pins.iter().filter(|&&p| p > from.saturating_add(near) && p.saturating_add(near) < to).count() as f32;
        // The hint applies to the opening bars.
        let start_frames = frame(first.unwrap_or(0.0) + START_SEC);
        let mut score = vec![f32::NEG_INFINITY; n * width];
        let mut back = vec![u16::MAX; n * width];
        // `score[t]` is the best path whose last bar ends at `t`.
        for t in lo..n {
            for i in 0..width.min(t - lo + 1) {
                let start = t - (lo + i);
                let (sec, tempo, off) = lengths[i];
                let on_beats = offsets[i].iter().map(|&o| self.onset[start + o]).sum::<f32>() / beats as f32;
                let emit = sec * (on_beats - BEAT_COST) + DOWN_WEIGHT * self.down[t] - tempo - if start < start_frames { off } else { 0.0 } - missed(start, t);
                let opens = first_frames.as_ref().is_none_or(|r| r.contains(&start));
                let (mut best, mut from) = (if opens { DOWN_WEIGHT * self.down[start] - missed(0, start) } else { f32::NEG_INFINITY }, u16::MAX);
                // The tempo may well break where the user had to set a point.
                let free = if pins.iter().any(|p| p.abs_diff(start) <= near) { PIN_CHANGE } else { 1.0 };
                for &(p, cost) in &steps[i] {
                    let value = score[start * width + p] - cost * free;
                    if value > best {
                        (best, from) = (value, p as u16);
                    }
                }
                score[t * width + i] = best + emit;
                back[t * width + i] = from;
            }
        }
        let ending = |a: usize| score[a] - missed(a / width, usize::MAX);
        let mut at = (0..score.len()).max_by(|&a, &b| ending(a).total_cmp(&ending(b)))?;
        if !score[at].is_finite() {
            return None;
        }
        let mut lines = Vec::new();
        loop {
            let (t, i) = (at / width, at % width);
            lines.push(t);
            let start = t - (lo + i);
            if back[at] == u16::MAX {
                lines.push(start);
                break;
            }
            at = start * width + usize::from(back[at]);
        }
        Some(lines.iter().rev().map(|&t| t as f64 * self.hop_sec).collect())
    }
}
