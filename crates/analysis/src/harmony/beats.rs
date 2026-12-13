use rayon::prelude::*;

use crate::beatfit::{estimate_tempo, OnsetEnvelope};

const SMOOTH_SIGMA: f64 = 1.5;
const NORM_RADIUS_SEC: f64 = 2.0;
const NORM_FLOOR: f32 = 0.15;
/// A beat on silence costs this much (onsets are normalised to about 1).
const BEAT_COST: f32 = 0.2;
/// Penalty of the largest allowed tempo change between two beats.
const CHANGE_COST: f32 = 0.6;
const START_SEC: f64 = 6.0;
const START_COST: f32 = 4.0;
const WINDOW_SEC: f64 = 12.0;
const HINT_NEAR: f64 = 1.3;
const MATCH_TOLERANCE: f64 = 0.15;
const PREFERRED_BPM: (f64, f64) = (60.0, 120.0);
const SNAP_FRAMES: usize = 3;

pub(super) struct Tracked {
    pub beats: Vec<f64>,
    pub alternative_bpm: Option<f64>,
    pub hint_matched: bool,
}

pub(super) fn normalised(env: &OnsetEnvelope) -> Vec<f32> {
    let radius = (3.0 * SMOOTH_SIGMA).ceil() as isize;
    let kernel: Vec<f32> = (-radius..=radius).map(|d| (-0.5 * (d as f64 / SMOOTH_SIGMA).powi(2)).exp() as f32).collect();
    let n = env.values.len() as isize;
    let smooth: Vec<f32> = (0..n)
        .map(|i| (-radius..=radius).filter_map(|d| env.values.get((i + d) as usize).map(|v| v * kernel[(d + radius) as usize])).sum())
        .collect();
    let global = smooth.iter().copied().fold(0.0, f32::max);
    if global <= 0.0 {
        return vec![0.0; smooth.len()];
    }
    // Local maximum per half second, then the maximum of the neighbouring blocks.
    let block = ((0.5 / env.hop_sec) as usize).max(1);
    let peaks: Vec<f32> = smooth.chunks(block).map(|c| c.iter().copied().fold(0.0, f32::max)).collect();
    let reach = (NORM_RADIUS_SEC / 0.5) as usize;
    smooth
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let b = i / block;
            let local = peaks[b.saturating_sub(reach)..(b + reach + 1).min(peaks.len())].iter().copied().fold(0.0, f32::max);
            v / local.max(NORM_FLOOR * global)
        })
        .collect()
}

/// Per length in `lo..=hi`, the lengths that may precede it: `(index, penalty)`, the penalty being
/// `cost` for a relative change of `unit` (log ratio) and growing with its square.
pub(super) fn transitions((lo, hi): (usize, usize), max_change: f64, cost: f32, unit: f64) -> Vec<Vec<(usize, f32)>> {
    let span = max_change.ln_1p();
    (lo..=hi)
        .map(|p| {
            (lo..=hi)
                .filter_map(|q| {
                    let ratio = (p as f64 / q as f64).ln().abs();
                    (ratio <= span || p.abs_diff(q) <= 1).then(|| (q - lo, cost * (ratio / unit).powi(2) as f32))
                })
                .collect()
        })
        .collect()
}

/// Best beat frames for one start period (in frames).
fn path(onset: &[f32], lags: (usize, usize), max_change: f64, period: f64, start_frames: usize) -> Vec<usize> {
    let (lo, hi) = lags;
    let width = hi - lo + 1;
    let n = onset.len();
    let max_change = max_change.max(1e-3);
    let steps = transitions(lags, max_change, CHANGE_COST, max_change.ln_1p());
    let start_cost: Vec<f32> = (lo..=hi).map(|p| START_COST * (p as f64 / period).log2().powi(2) as f32).collect();

    let mut score = vec![f32::NEG_INFINITY; n * width];
    let mut back = vec![u16::MAX; n * width];
    for t in 0..n {
        for l in 0..width {
            let lag = lo + l;
            let (mut best, mut from) = (0.0_f32, u16::MAX);
            if t >= lag {
                for &(q, cost) in &steps[l] {
                    let value = score[(t - lag) * width + q] - cost;
                    if value > best {
                        (best, from) = (value, q as u16);
                    }
                }
            }
            let prior = if t < start_frames { start_cost[l] } else { 0.0 };
            score[t * width + l] = best + onset[t] - BEAT_COST - prior;
            back[t * width + l] = from;
        }
    }
    let Some(mut at) = (0..score.len()).max_by(|&a, &b| score[a].total_cmp(&score[b])) else { return Vec::new() };
    let mut frames = Vec::new();
    loop {
        let (t, l) = (at / width, at % width);
        frames.push(t);
        if back[at] == u16::MAX {
            break;
        }
        at = (t - lo - l) * width + usize::from(back[at]);
    }
    frames.reverse();
    frames
}

/// F-measure of "beats land on onsets" and "onsets are on beats", with a mild tempo preference.
fn quality(onset: &[f32], peaks: &[usize], frames: &[usize], hop_sec: f64) -> f64 {
    if frames.len() < 2 {
        return 0.0;
    }
    let near = |t: usize| onset[t.saturating_sub(2)..(t + 3).min(onset.len())].iter().copied().fold(0.0, f32::max);
    let precision = frames.iter().map(|&t| f64::from(near(t))).sum::<f64>() / frames.len() as f64;
    let total: f64 = peaks.iter().map(|&p| f64::from(onset[p]).powi(2)).sum();
    let caught: f64 = peaks
        .iter()
        .filter(|&&p| {
            let i = frames.partition_point(|&f| f < p);
            frames[i.saturating_sub(1)..(i + 1).min(frames.len())].iter().any(|f| f.abs_diff(p) <= 3)
        })
        .map(|&p| f64::from(onset[p]).powi(2))
        .sum();
    let recall = caught / total.max(1e-9);
    let bpm = frames_bpm(frames, hop_sec);
    let outside = (PREFERRED_BPM.0 / bpm).log2().max((bpm / PREFERRED_BPM.1).log2()).max(0.0);
    2.0 * precision * recall / (precision + recall).max(1e-9) * (-0.5 * outside * outside).exp()
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}

fn start_bpm(beats: &[f64]) -> f64 {
    60.0 / median(beats.windows(2).take(4).map(|w| w[1] - w[0]).collect()).max(1e-3)
}

fn frames_bpm(frames: &[usize], hop_sec: f64) -> f64 {
    start_bpm(&frames.iter().map(|&f| f as f64 * hop_sec).collect::<Vec<_>>())
}

/// Half and double count as agreeing.
fn matches_hint(bpm: f64, hint: f64) -> bool {
    [0.5, 1.0, 2.0].iter().any(|m| (hint * m / bpm - 1.0).abs() <= MATCH_TOLERANCE)
}

/// Beats evenly spaced in each bar, snapped to the onsets, continued at both ends over `span`.
pub(super) fn from_barlines(env: &OnsetEnvelope, lines: &[f64], per_bar: usize, span: (f64, f64)) -> (Vec<f64>, Vec<usize>) {
    let step = |a: f64, b: f64| (b - a) / per_bar as f64;
    let (first_step, last_step) = (step(lines[0], lines[1]), step(lines[lines.len() - 2], lines[lines.len() - 1]));
    let before = ((lines[0] - span.0) / first_step + 0.5).floor().max(0.0) as usize;
    let mut times: Vec<f64> = (1..=before).rev().map(|k| lines[0] - k as f64 * first_step).collect();
    let mut downbeats = Vec::new();
    for w in lines.windows(2) {
        downbeats.push(times.len());
        times.extend((0..per_bar).map(|k| w[0] + k as f64 * step(w[0], w[1])));
    }
    let end = lines[lines.len() - 1];
    if end <= span.1 + last_step / 2.0 {
        downbeats.push(times.len());
        times.push(end);
        let after = ((span.1 - end) / last_step + 0.5).floor().max(0.0) as usize;
        times.extend((1..=after).map(|k| end + k as f64 * last_step));
    }
    let snap = |t: f64| refine(env, (t / env.hop_sec).round().max(0.0) as usize);
    (times.into_iter().map(snap).collect(), downbeats)
}

/// Local BPM per beat: median of the neighbouring intervals.
pub(super) fn tempo_curve(beats: &[f64]) -> Vec<f64> {
    let intervals: Vec<f64> = beats.windows(2).map(|w| w[1] - w[0]).collect();
    (0..beats.len())
        .map(|i| 60.0 / median(intervals[i.saturating_sub(3).min(intervals.len())..(i + 3).min(intervals.len())].to_vec()).max(1e-3))
        .collect()
}

pub(super) fn track(env: &OnsetEnvelope, hint: Option<f64>, range: (f64, f64), max_change: f64) -> Option<Tracked> {
    let (slow, fast) = (range.0.max(20.0), range.1.min(400.0));
    if slow > fast || env.hop_sec <= 0.0 {
        return None;
    }
    let onset = normalised(env);
    let frames_of = |bpm: f64| 60.0 / (bpm * env.hop_sec);
    let lags = ((frames_of(fast).round() as usize).max(2), frames_of(slow).round() as usize);
    if onset.len() < 4 * lags.0 || onset.iter().all(|&v| v <= 0.0) {
        return None;
    }

    let start = OnsetEnvelope {
        values: env.values[..((WINDOW_SEC / env.hop_sec) as usize).min(env.values.len())].to_vec(),
        hop_sec: env.hop_sec,
    };
    let mut candidates: Vec<f64> = Vec::new();
    let found = estimate_tempo(&start, (slow, fast)).into_iter().chain(estimate_tempo(env, (slow, fast)));
    for bpm in found.flat_map(|(bpm, _)| [bpm, bpm * 2.0, bpm / 2.0]) {
        if (slow..=fast).contains(&bpm) && candidates.iter().all(|c| (c / bpm - 1.0).abs() > 0.05) {
            candidates.push(bpm);
        }
    }
    if let Some(h) = hint {
        let near: Vec<f64> = candidates.iter().copied().filter(|c| (c / h).ln().abs() < f64::ln(HINT_NEAR)).collect();
        if !near.is_empty() {
            candidates = near;
        }
    }
    if candidates.is_empty() {
        candidates.push(hint.unwrap_or(100.0).clamp(slow, fast));
    }

    let peaks: Vec<usize> = (1..onset.len() - 1).filter(|&i| onset[i] > 0.1 && onset[i] > onset[i - 1] && onset[i] >= onset[i + 1]).collect();
    let start_frames = (START_SEC / env.hop_sec) as usize;
    let mut paths: Vec<(f64, Vec<usize>)> = candidates
        .par_iter()
        .map(|&bpm| {
            let frames = path(&onset, lags, max_change, frames_of(bpm), start_frames);
            (quality(&onset, &peaks, &frames, env.hop_sec), frames)
        })
        .collect();
    paths.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut paths = paths.into_iter();
    let (best_quality, best) = paths.next()?;
    if best.len() < 2 {
        return None;
    }
    let beats: Vec<f64> = best.iter().map(|&f| refine(env, f)).collect();
    let bpm = start_bpm(&beats);
    let alternative_bpm = paths
        .filter(|(q, f)| *q > 0.8 * best_quality && f.len() > 1)
        .map(|(_, f)| frames_bpm(&f, env.hop_sec))
        .find(|other| (other / bpm - 1.0).abs() > 0.1);
    // Judged on the whole song, not on beats that the hint itself confines.
    let hint_matched = hint.is_none_or(|h| estimate_tempo(env, (30.0, 240.0)).iter().any(|c| matches_hint(c.0, h)));
    Some(Tracked { beats, alternative_bpm, hint_matched })
}

/// Sub-frame time of the onset peak next to `frame`, or the frame itself when there is none.
fn refine(env: &OnsetEnvelope, frame: usize) -> f64 {
    let v = &env.values;
    let lo = frame.saturating_sub(SNAP_FRAMES).max(1);
    let hi = (frame + SNAP_FRAMES + 1).min(v.len().saturating_sub(1));
    let floor = 0.05 * v.iter().copied().fold(0.0, f32::max);
    let peak = (lo..hi).filter(|&i| v[i] > floor && v[i] >= v[i - 1] && v[i] >= v[i + 1]).max_by(|&a, &b| v[a].total_cmp(&v[b]));
    let Some(i) = peak else { return frame as f64 * env.hop_sec };
    let curvature = v[i - 1] - 2.0 * v[i] + v[i + 1];
    let shift = if curvature < 0.0 { 0.5 * (v[i - 1] - v[i + 1]) / curvature } else { 0.0 };
    (i as f64 + f64::from(shift)) * env.hop_sec
}
