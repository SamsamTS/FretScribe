//! Small signal-processing helpers shared by the analysis modules.

use std::f64::consts::TAU;

/// Periodic Hann window of `n` samples.
pub(crate) fn hann(n: usize) -> Vec<f32> {
    (0..n).map(|i| (0.5 - 0.5 * (TAU * i as f64 / n as f64).cos()) as f32).collect()
}

/// Mean of each value's neighbourhood (window `2 * radius + 1`, shorter at the ends).
pub(crate) fn moving_mean(values: &[f32], radius: usize) -> impl Iterator<Item = f64> {
    let mut prefix = vec![0.0_f64];
    prefix.extend(values.iter().scan(0.0, |acc, &v| {
        *acc += f64::from(v);
        Some(*acc)
    }));
    let n = values.len();
    (0..n).map(move |k| {
        let (a, b) = (k.saturating_sub(radius), (k + radius + 1).min(n));
        (prefix[b] - prefix[a]) / (b - a) as f64
    })
}
