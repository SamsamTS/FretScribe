use fretscribe_core::TimeSignature;

use crate::beatfit::OnsetEnvelope;

use super::tonal::Tonal;
use super::{MeterCandidate, MeterHint};

const CHANGE_WEIGHT: f32 = 1.0;
const LOW_WEIGHT: f32 = 0.35;
const TONIC_WEIGHT: f32 = 0.1;
const PERIOD_WEIGHT: f32 = 0.2;
const PHASE_JUMP_COST: f32 = 2.5;
const CONFIDENCE_BARS: usize = 4;
const METER_SHARPNESS: f32 = 12.0;

pub(super) struct Bars {
    pub meter: Vec<MeterCandidate>,
    /// `(beat index, confidence)`.
    pub downbeats: Vec<(usize, f32)>,
}

/// Tracked beats in one bar: 6/8 counts its two dotted quarters.
pub(super) fn beats_per_bar(sig: TimeSignature) -> usize {
    let n = usize::from(sig.numerator);
    if sig.denominator >= 8 && n > 3 && n.is_multiple_of(3) {
        n / 3
    } else {
        n.max(1)
    }
}

fn mean(v: impl Iterator<Item = f32>) -> f32 {
    let (sum, n) = v.fold((0.0, 0), |(s, n), x| (s + x, n + 1));
    sum / n.max(1) as f32
}

/// How much stronger the onsets between beats are at the thirds than at the halves, -1..1.
fn ternary(times: &[f64], onsets: &OnsetEnvelope) -> f32 {
    let at = |t: f64| (-2..=2).map(|d| onsets.at(t + f64::from(d) * onsets.hop_sec)).fold(0.0, f32::max);
    let (mut thirds, mut halves, mut on) = (0.0, 0.0, 0.0);
    for w in times.windows(2) {
        let d = w[1] - w[0];
        thirds += (at(w[0] + d / 3.0) + at(w[0] + d * 2.0 / 3.0)) / 2.0;
        halves += at(w[0] + d / 2.0);
        on += at(w[0]);
    }
    // Relative to the beats, so that near-silence between them counts as neither.
    ((thirds - halves) / on.max(1e-6)).clamp(-1.0, 1.0)
}

fn phase_scores(evidence: &[f32], length: usize, from: usize, to: usize) -> Vec<f32> {
    (0..length)
        .map(|phase| mean((from..to).filter(|i| i % length == phase).map(|i| evidence[i])))
        .collect()
}

/// How much each beat looks like the start of a bar.
pub(super) fn evidence(times: &[f64], tonal: &Tonal, low: &OnsetEnvelope) -> Vec<f32> {
    let n = times.len();
    let near = |env: &OnsetEnvelope, t: f64| (-3..=3).map(|d| env.at(t + f64::from(d) * env.hop_sec)).fold(0.0, f32::max);
    let low: Vec<f32> = times.iter().map(|&t| near(low, t)).collect();
    let low_top = low.iter().copied().fold(0.0, f32::max).max(1e-9);
    // Changes into or out of "no chord" count, a change inside silence does not happen.
    (0..n)
        .map(|i| {
            let beat = &tonal.beats[i];
            let tonic = beat.chord.is_some_and(|c| c.root == beat.key.tonic);
            CHANGE_WEIGHT * tonal.change[i] + LOW_WEIGHT * low[i] / low_top + if tonic { TONIC_WEIGHT * beat.key_confidence } else { 0.0 }
        })
        .collect()
}

/// Best downbeats for bars of `length` beats.
fn downbeats(evidence: &[f32], length: usize) -> Vec<usize> {
    let average = mean(evidence.iter().copied());
    let reward = |t: usize, pos: usize| if pos == 0 { evidence[t] - average } else { 0.0 };
    let mut score: Vec<f32> = (0..length).map(|p| reward(0, p)).collect();
    let mut back = vec![vec![0; length]; evidence.len()];
    for (t, pointers) in back.iter_mut().enumerate().skip(1) {
        let top = (0..length).max_by(|&a, &b| score[a].total_cmp(&score[b])).unwrap_or(0);
        score = (0..length)
            .map(|pos| {
                let from = (pos + length - 1) % length;
                let (value, prev) = if score[from] >= score[top] - PHASE_JUMP_COST {
                    (score[from], from)
                } else {
                    (score[top] - PHASE_JUMP_COST, top)
                };
                pointers[pos] = prev;
                value + reward(t, pos)
            })
            .collect();
    }
    let mut pos = (0..length).max_by(|&a, &b| score[a].total_cmp(&score[b])).unwrap_or(0);
    let mut found = Vec::new();
    for t in (0..evidence.len()).rev() {
        if pos == 0 {
            found.push(t);
        }
        pos = back[t][pos];
    }
    found.reverse();
    found
}

pub(super) fn find(times: &[f64], tonal: &Tonal, onsets: &OnsetEnvelope, low: &OnsetEnvelope, hint: MeterHint) -> Bars {
    let n = times.len();
    let none = Bars { meter: Vec::new(), downbeats: Vec::new() };
    if n < 4 || tonal.beats.len() != n {
        return none;
    }
    let evidence = evidence(times, tonal, low);
    let ternary = ternary(times, onsets);

    let sigs: Vec<(TimeSignature, f32)> = match hint {
        MeterHint::Fixed(sig) => vec![(sig, 0.0)],
        MeterHint::Auto => [(4, 4, 0.04), (3, 4, 0.02), (2, 4, 0.0), (6, 8, 0.0)]
            .iter()
            .map(|&(a, b, prior)| (TimeSignature::new(a, b), prior))
            .collect(),
    };
    let scored: Vec<(TimeSignature, f32)> = sigs
        .iter()
        .map(|&(sig, prior)| {
            let length = beats_per_bar(sig);
            let phases = phase_scores(&evidence, length, 0, n);
            let best = phases.iter().copied().fold(f32::MIN, f32::max);
            let rest = (phases.iter().sum::<f32>() - best) / (length.max(2) - 1) as f32;
            let average = mean(tonal.change.iter().copied());
            let period = mean((length..n).map(|i| (tonal.change[i] - average) * (tonal.change[i - length] - average)));
            let feel = if sig.denominator == 8 { ternary } else { -ternary };
            let feel = if sig == TimeSignature::new(2, 4) || sig.denominator == 8 { 0.2 * feel } else { 0.0 };
            (sig, best - rest + PERIOD_WEIGHT * period + prior + feel)
        })
        .collect();
    let norm: f32 = scored.iter().map(|s| (METER_SHARPNESS * s.1).exp()).sum();
    let mut meter: Vec<MeterCandidate> = scored
        .iter()
        .map(|&(sig, s)| MeterCandidate { sig, confidence: (METER_SHARPNESS * s).exp() / norm })
        .collect();
    meter.sort_by(|a, b| b.confidence.total_cmp(&a.confidence));
    let Some(best) = meter.first() else { return none };

    let length = beats_per_bar(best.sig);
    let downbeats = rate(&evidence, length, &downbeats(&evidence, length));
    Bars { meter, downbeats }
}

/// `(beat index, confidence)`: how far this phase leads the others over the bars around each downbeat.
pub(super) fn rate(evidence: &[f32], length: usize, downbeats: &[usize]) -> Vec<(usize, f32)> {
    downbeats
        .iter()
        .map(|&i| {
            let span = CONFIDENCE_BARS * length;
            let phases = phase_scores(evidence, length, i.saturating_sub(span), (i + span).min(evidence.len()));
            let own = phases[i % length];
            let other = phases.iter().enumerate().filter(|(p, _)| *p != i % length).map(|(_, &v)| v).fold(0.0, f32::max);
            (i, (2.0 * (own - other) / own.max(0.1)).clamp(0.0, 1.0))
        })
        .collect()
}
