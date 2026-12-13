use crate::{compute_spectrogram, Spectrogram, SpectrogramParams};

use super::{BeatHarmony, Chord, Key, Quality};

/// E2..E6.
const LOW_MIDI: f32 = 40.0;
const HIGH_MIDI: f32 = 88.0;
const BASS_TOP_MIDI: usize = 55;
pub(super) const BINS: u8 = 3;
const HOP_SIZE: usize = 2048;
const DB_FLOOR: f32 = -90.0;
/// Weight of the last third of a beat, where the next chord already sounds in the windows.
const TAIL_WEIGHT: f32 = 0.35;
const COMPRESSION: f32 = 40.0;
const SILENCE: f32 = 0.03;

/// In `Quality` order.
const QUALITIES: [(Quality, &[usize], f32); 8] = [
    (Quality::Maj, &[0, 4, 7], 0.0),
    (Quality::Min, &[0, 3, 7], 0.0),
    (Quality::Dom7, &[0, 4, 7, 10], 0.06),
    (Quality::Maj7, &[0, 4, 7, 11], 0.06),
    (Quality::Min7, &[0, 3, 7, 10], 0.06),
    (Quality::Dim, &[0, 3, 6], 0.07),
    (Quality::Sus4, &[0, 5, 7], 0.07),
    (Quality::Aug, &[0, 4, 8], 0.08),
];
const HARMONICS: [usize; 5] = [0, 0, 7, 0, 4];
const HARMONIC_DECAY: f32 = 0.55;
const BASS_WEIGHT: f32 = 0.15;
/// Softmax sharpness of a cosine similarity.
const CHORD_SHARPNESS: f32 = 30.0;
/// A chroma this close to flat (cosine) is better explained by no chord.
const FLAT_LIMIT: f32 = 0.92;
const NO_CHORD_SIM: f32 = 0.45;
const CHORD_SWITCH: f32 = 0.3;
const DIATONIC_BOOST: f32 = 3.0;

const KEY_PROFILES: [[f32; 12]; 2] = [
    [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88],
    [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17],
];
const KEY_SHARPNESS: f32 = 12.0;
const KEY_SWITCH: f32 = 0.002;
/// Correlation lead over the next key that counts as unambiguous.
const KEY_CLEAR_MARGIN: f32 = 0.12;
/// Bar keys: only chords this likely count.
const KEY_CHORD_CONFIDENCE: f32 = 0.6;
/// Extra weight of the key's own triad over the other chords in its scale.
const TONIC_CHORD: f32 = 0.5;
const PROFILE_WEIGHT: f32 = 0.5;
const BAR_SHARPNESS: f32 = 1.0;
const BAR_SWITCH: f32 = 0.001;
/// Bars on each side that the confidence of a bar's key looks at.
const KEY_REACH: usize = 4;

pub(super) struct Tonal {
    pub beats: Vec<BeatHarmony>,
    /// Probability that the chord changes at this beat.
    pub change: Vec<f32>,
    /// Per beat, how well each of the 24 keys' profiles matches the chroma around it.
    key_match: Vec<Vec<f32>>,
}

struct Chroma {
    all: [f32; 12],
    bass: [f32; 12],
    /// Summed amplitude, relative to the loudest beat.
    level: f32,
}

pub(super) fn amplitude(value: f32) -> f32 {
    if value <= 0.0 {
        0.0
    } else {
        10f32.powf((value * -DB_FLOOR + DB_FLOOR) / 20.0)
    }
}

fn beat_chroma(spec: &Spectrogram, times: &[f64]) -> Vec<Chroma> {
    let notes = (HIGH_MIDI - LOW_MIDI) as usize + 1;
    let row_weight = [0.5, 1.0, 0.5];
    let beats: Vec<(Vec<f32>, f32)> = times
        .iter()
        .enumerate()
        .map(|(i, &start)| {
            let end = times.get(i + 1).copied().unwrap_or_else(|| start + if i > 0 { start - times[i - 1] } else { 0.5 });
            let split = start + (end - start) * 2.0 / 3.0;
            let first = (spec.sec_to_frame(start).round().max(0.0) as usize).min(spec.n_frames.saturating_sub(1));
            let last = (spec.sec_to_frame(end).round() as usize).clamp(first + 1, spec.n_frames);
            let mut sum = vec![0.0; notes];
            let mut total = 0.0;
            for frame in first..last {
                let weight = if spec.frame_to_sec(frame as f64) < split { 1.0 } else { TAIL_WEIGHT };
                total += weight;
                for (note, slot) in sum.iter_mut().enumerate() {
                    let centre = note * usize::from(BINS);
                    let value: f32 = (0..3)
                        .filter_map(|k| (centre + k).checked_sub(1).filter(|&r| r < spec.n_rows).map(|r| row_weight[k] * amplitude(spec.value(r, frame))))
                        .sum();
                    *slot += weight * value;
                }
            }
            sum.iter_mut().for_each(|v| *v /= f32::max(total, 1e-6));
            let level = sum.iter().sum();
            (sum, level)
        })
        .collect();
    let loudest = beats.iter().map(|b| b.1).fold(0.0, f32::max).max(1e-3);
    beats
        .into_iter()
        .map(|(notes, level)| {
            let (mut all, mut bass) = ([0.0; 12], [0.0; 12]);
            for (i, v) in notes.iter().enumerate() {
                let midi = LOW_MIDI as usize + i;
                // Only local maxima keep their full weight: window leakage reaches the neighbours.
                let neighbour = notes.get(i.wrapping_sub(1)).copied().unwrap_or(0.0).max(notes.get(i + 1).copied().unwrap_or(0.0));
                let amount = if *v >= neighbour { *v } else { 0.2 * v };
                all[midi % 12] += amount;
                if midi < BASS_TOP_MIDI {
                    bass[midi % 12] += amount;
                }
            }
            let top = all.iter().copied().fold(0.0, f32::max).max(1e-9);
            let compress = |v: f32| (1.0 + COMPRESSION * v / top).ln();
            let (all, bass) = (all.map(compress), bass.map(compress));
            Chroma { all, bass, level: level / loudest }
        })
        .collect()
}

fn unit(mut v: [f32; 12]) -> [f32; 12] {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    v.iter_mut().for_each(|x| *x /= norm);
    v
}

pub(super) fn dot(a: &[f32; 12], b: &[f32; 12]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn chord_of(state: usize) -> Chord {
    Chord { root: (state % 12) as u8, quality: QUALITIES[state / 12].0 }
}

fn templates() -> Vec<([f32; 12], f32)> {
    QUALITIES
        .iter()
        .flat_map(|&(_, tones, penalty)| {
            (0..12).map(move |root| {
                let mut t = [0.0; 12];
                for tone in tones {
                    for (h, interval) in HARMONICS.iter().enumerate() {
                        t[(root + tone + interval) % 12] += HARMONIC_DECAY.powi(h as i32);
                    }
                }
                (unit(t), penalty)
            })
        })
        .collect()
}

fn diatonic(chord: Chord, key: Key) -> bool {
    const MAJOR: u16 = 0b1010_1011_0101;
    // Natural minor plus the raised seventh.
    const MINOR: u16 = 0b1101_1010_1101;
    let scale = if key.minor { MINOR } else { MAJOR };
    QUALITIES[chord.quality as usize].1.iter().all(|&t| scale >> ((usize::from(chord.root) + t + 12 - usize::from(key.tonic)) % 12) & 1 == 1)
}

struct Smoothed {
    path: Vec<usize>,
    posterior: Vec<Vec<f32>>,
    /// Probability that the state differs from the previous beat's.
    change: Vec<f32>,
}

/// Sticky HMM: leaving a state costs `switch`, shared between the targets by `weight(step, target)`.
fn smooth(likelihood: &[Vec<f32>], switch: f32, weight: impl Fn(usize, usize) -> f32) -> Smoothed {
    let n = likelihood.len();
    let states = likelihood.first().map_or(0, Vec::len);
    let normalise = |v: &mut Vec<f32>| {
        let sum: f32 = v.iter().sum();
        v.iter_mut().for_each(|x| *x /= sum.max(1e-30));
    };
    let jump: Vec<Vec<f32>> = (0..n)
        .map(|t| {
            let mut w: Vec<f32> = (0..states).map(|j| weight(t, j)).collect();
            normalise(&mut w);
            w.iter_mut().for_each(|x| *x *= switch);
            w
        })
        .collect();
    let stay = 1.0 - switch;

    let mut forward = likelihood.to_vec();
    let mut best = likelihood.to_vec();
    let mut back = vec![vec![0; states]; n];
    if n > 0 {
        normalise(&mut forward[0]);
        normalise(&mut best[0]);
    }
    for t in 1..n {
        let previous = best[t - 1].clone();
        let top = (0..states).max_by(|&a, &b| previous[a].total_cmp(&previous[b])).unwrap_or(0);
        for j in 0..states {
            forward[t][j] *= stay * forward[t - 1][j] + jump[t][j];
            let (kept, moved) = (previous[j] * (stay + jump[t][j]), previous[top] * jump[t][j]);
            back[t][j] = if kept >= moved { j } else { top };
            best[t][j] *= kept.max(moved);
        }
        normalise(&mut forward[t]);
        normalise(&mut best[t]);
    }

    let mut backward = vec![vec![1.0; states]; n];
    let mut change = vec![0.0; n];
    for t in (1..n).rev() {
        let into: Vec<f32> = (0..states).map(|j| likelihood[t][j] * backward[t][j]).collect();
        let shared: f32 = (0..states).map(|j| jump[t][j] * into[j]).sum();
        let mut previous: Vec<f32> = into.iter().map(|x| stay * x + shared).collect();
        let mut same = 0.0;
        let mut total = 0.0;
        for i in 0..states {
            same += forward[t - 1][i] * (stay + jump[t][i]) * into[i];
            total += forward[t - 1][i] * previous[i];
        }
        change[t] = (1.0 - same / total.max(1e-30)).clamp(0.0, 1.0);
        normalise(&mut previous);
        backward[t - 1] = previous;
    }

    let posterior: Vec<Vec<f32>> = forward
        .iter()
        .zip(&backward)
        .map(|(f, b)| {
            let mut p: Vec<f32> = f.iter().zip(b).map(|(x, y)| x * y).collect();
            normalise(&mut p);
            p
        })
        .collect();

    let mut path = vec![0; n];
    if let Some(last) = best.last() {
        let mut state = (0..states).max_by(|&a, &b| last[a].total_cmp(&last[b])).unwrap_or(0);
        for t in (0..n).rev() {
            path[t] = state;
            state = back[t][state];
        }
    }
    Smoothed { path, posterior, change }
}

fn key_of(state: usize) -> Key {
    Key { tonic: (state % 12) as u8, minor: state >= 12 }
}

fn chord_fit(chord: Chord, key: Key) -> f32 {
    let tonic = chord.root == key.tonic
        && match chord.quality {
            Quality::Maj | Quality::Maj7 => !key.minor,
            Quality::Min | Quality::Min7 => key.minor,
            _ => false,
        };
    f32::from(diatonic(chord, key)) + if tonic { TONIC_CHORD } else { 0.0 }
}

/// Replaces the keys by one per bar, told mainly by its confident chords. `bars`: first beats.
pub(super) fn key_bars(tonal: &mut Tonal, bars: &[usize]) {
    let n = tonal.beats.len();
    if bars.is_empty() || n == 0 {
        return;
    }
    let mut edges: Vec<usize> = std::iter::once(0).chain(bars.iter().copied().filter(|&b| b > 0 && b < n)).collect();
    edges.push(n);
    // Per bar: the evidence for each key, and the weight it rests on.
    let evidence: Vec<([f32; 24], f32)> = edges
        .windows(2)
        .map(|bar| {
            let mut sum = [0.0; 24];
            let mut total = 0.0;
            for i in bar[0]..bar[1] {
                let beat = &tonal.beats[i];
                let chord = beat.chord.filter(|_| beat.chord_confidence >= KEY_CHORD_CONFIDENCE);
                total += chord.map_or(0.0, |_| beat.chord_confidence);
                for (k, slot) in sum.iter_mut().enumerate() {
                    let fit = chord.map_or(0.0, |c| beat.chord_confidence * chord_fit(c, key_of(k)));
                    *slot += fit + PROFILE_WEIGHT * tonal.key_match[i][k];
                }
            }
            (sum, total)
        })
        .collect();
    let likelihood: Vec<Vec<f32>> = evidence
        .iter()
        .map(|(sum, _)| {
            let top = sum.iter().copied().fold(f32::MIN, f32::max);
            sum.iter().map(|v| (BAR_SHARPNESS * (v - top)).exp()).collect()
        })
        .collect();
    let smoothed = smooth(&likelihood, BAR_SWITCH, |_, _| 1.0);
    for (b, bar) in edges.windows(2).enumerate() {
        let best = smoothed.path[b];
        let around = &evidence[b.saturating_sub(KEY_REACH)..(b + KEY_REACH + 1).min(evidence.len())];
        let total: f32 = around.iter().map(|e| e.1).sum();
        let sums: [f32; 24] = std::array::from_fn(|k| around.iter().map(|e| e.0[k]).sum::<f32>() / total.max(1.0));
        // Mostly how sure the key signature is, which the relative key shares; half of it rests on
        // telling the two apart.
        let relative = if best < 12 { 12 + (best + 9) % 12 } else { (best + 3) % 12 };
        let other = |v: &[f32]| (0..24).filter(|&k| k != best && k != relative).map(|k| v[k]).fold(f32::MIN, f32::max);
        let posterior = &smoothed.posterior[b];
        let sure = posterior[best] + posterior[relative] - other(posterior);
        let mode = 0.5 + 0.5 * (posterior[best] - posterior[relative]).clamp(0.0, 1.0);
        let confidence = mode * sure.clamp(0.0, 1.0) * ((sums[best] - other(&sums)) / KEY_CLEAR_MARGIN).clamp(0.0, 1.0);
        for beat in &mut tonal.beats[bar[0]..bar[1]] {
            (beat.key, beat.key_confidence) = (key_of(best), confidence * total.min(1.0));
        }
    }
}

fn keys(chroma: &[Chroma], window: usize) -> (Vec<Key>, Vec<f32>, Vec<Vec<f32>>) {
    let profiles: Vec<[f32; 12]> = (0..24)
        .map(|k| {
            let base = KEY_PROFILES[k / 12];
            let mean = base.iter().sum::<f32>() / 12.0;
            unit(std::array::from_fn(|pc| base[(pc + 12 - k % 12) % 12] - mean))
        })
        .collect();
    let half = (window / 2).max(1);
    let correlation: Vec<Vec<f32>> = (0..chroma.len())
        .map(|i| {
            let mut sum = [0.0; 12];
            for c in &chroma[i.saturating_sub(half)..(i + half).min(chroma.len())] {
                if c.level > SILENCE {
                    sum.iter_mut().zip(unit(c.all)).for_each(|(s, v)| *s += v);
                }
            }
            let mean = sum.iter().sum::<f32>() / 12.0;
            let centred = unit(sum.map(|v| v - mean));
            profiles.iter().map(|p| dot(&centred, p)).collect()
        })
        .collect();
    // The windows overlap: without the division each beat counts many times.
    let likelihood: Vec<Vec<f32>> = correlation
        .iter()
        .map(|c| c.iter().map(|r| (KEY_SHARPNESS * r / (half as f32).sqrt()).exp()).collect())
        .collect();
    let smoothed = smooth(&likelihood, KEY_SWITCH, |_, _| 1.0);
    let keys = smoothed.path.iter().map(|&s| key_of(s)).collect();
    let confidence = smoothed
        .path
        .iter()
        .zip(smoothed.posterior.iter().zip(&correlation))
        .map(|(&best, (p, c))| {
            let lead = |v: &[f32]| v[best] - v.iter().enumerate().filter(|(s, _)| *s != best).map(|(_, &v)| v).fold(-1.0, f32::max);
            lead(p).clamp(0.0, 1.0) * (lead(c) / KEY_CLEAR_MARGIN).clamp(0.0, 1.0)
        })
        .collect();
    (keys, confidence, correlation)
}

/// Constant-Q over `range` (MIDI notes, both included), tuned to `cents`.
pub(super) fn constant_q(mono: &[f32], sample_rate: u32, cents: f32, range: (f32, f32), max_window_sec: f32, hop_size: usize) -> Spectrogram {
    let offset = cents / 100.0;
    let params = SpectrogramParams {
        q: 30.0,
        max_window_sec,
        hop_size,
        min_midi: range.0 + offset,
        max_midi: range.1 + offset + 0.5,
        bins_per_semitone: BINS,
        db_floor: DB_FLOOR,
        ..Default::default()
    };
    compute_spectrogram(mono, sample_rate, &params)
}

pub(super) fn spectrogram(mono: &[f32], sample_rate: u32, cents: f32) -> Spectrogram {
    constant_q(mono, sample_rate, cents, (LOW_MIDI, HIGH_MIDI), 0.4, HOP_SIZE)
}

pub(super) fn analyse(spec: &Spectrogram, times: &[f64], key_window: usize) -> Tonal {
    let chroma = beat_chroma(spec, times);
    let (keys, key_confidence, key_match) = keys(&chroma, key_window);

    let templates = templates();
    let none = templates.len();
    let likelihood: Vec<Vec<f32>> = chroma
        .iter()
        .map(|c| {
            let all = unit(c.all);
            let bass = unit(c.bass);
            let flatness = dot(&all, &unit([1.0; 12]));
            let silent = c.level <= SILENCE;
            let mut l: Vec<f32> = templates
                .iter()
                .enumerate()
                .map(|(s, (t, penalty))| {
                    let sim = dot(&all, t) - penalty + BASS_WEIGHT * bass[s % 12];
                    if silent { 1e-9 } else { (CHORD_SHARPNESS * (sim - 1.0)).exp() }
                })
                .collect();
            let no_chord = NO_CHORD_SIM + (flatness - FLAT_LIMIT).max(0.0) * 6.0;
            l.push(if silent { 1.0 } else { (CHORD_SHARPNESS * (no_chord - 1.0)).exp() });
            l
        })
        .collect();
    let smoothed = smooth(&likelihood, CHORD_SWITCH, |t, s| {
        if s < none && diatonic(chord_of(s), keys[t]) { DIATONIC_BOOST } else { 1.0 }
    });

    let half = (key_window / 2).max(1);
    let tonal_share = |t: usize| {
        let around = &smoothed.path[t.saturating_sub(half)..(t + half).min(smoothed.path.len())];
        around.iter().filter(|&&s| s < none).count() as f32 / around.len().max(1) as f32
    };
    let beats = smoothed
        .path
        .iter()
        .enumerate()
        .map(|(t, &state)| {
            let p = &smoothed.posterior[t];
            let mut others: Vec<usize> = (0..none).filter(|&s| s != state).collect();
            others.sort_by(|&a, &b| p[b].total_cmp(&p[a]));
            BeatHarmony {
                time_sec: 0.0,
                chord: (state < none).then(|| chord_of(state)),
                chord_confidence: p[state],
                key: keys[t],
                key_confidence: key_confidence[t] * tonal_share(t),
                alternatives: std::array::from_fn(|i| (chord_of(others[i]), p[others[i]])),
            }
        })
        .collect();
    Tonal { beats, change: smoothed.change, key_match }
}
