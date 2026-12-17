//! Limits for dragging a barline so the edit never fails in `core::Project::move_measure_start`.

use fretscribe_core::{Measure, MAX_BPM, MIN_BPM};

const MARGIN_SEC: f64 = 2e-3;
const TEMPO_MARGIN_SEC: f64 = 1e-6;

/// Shortest and longest length `m` can be refitted to.
fn spans(m: &Measure) -> (f64, f64) {
    let beats = m.time_sig.beats();
    ((beats * 60.0 / MAX_BPM).max(MARGIN_SEC) + TEMPO_MARGIN_SEC, beats * 60.0 / MIN_BPM - TEMPO_MARGIN_SEC)
}

/// Allowed range of the new start of measure `index`, so that the measures refitted by
/// `core::Project::move_measure_start` keep a valid tempo. The range is never inverted.
pub fn drag_limits(measures: &[Measure], index: usize, ripple: bool) -> (f64, f64) {
    let Some(current) = measures.get(index) else {
        return (0.0, 0.0);
    };
    let (mut lo, mut hi) = (f64::NEG_INFINITY, f64::INFINITY);

    if let Some(prev) = index.checked_sub(1).and_then(|p| measures.get(p)) {
        let (min, max) = spans(prev);
        (lo, hi) = (prev.start_sec + min, prev.start_sec + max);
    }

    // The first barline that stays, and the measure ending there.
    let stop = if ripple { (index + 1..measures.len()).find(|&j| measures[j].locked).unwrap_or(measures.len()) } else { index + 1 };
    if let Some(end) = measures.get(stop) {
        let last = &measures[stop - 1];
        let (min, max) = spans(last);
        let ahead = last.start_sec - current.start_sec;
        (lo, hi) = (lo.max(end.start_sec - ahead - max), hi.min(end.start_sec - ahead - min));
    }

    if lo <= hi {
        (lo, hi)
    } else {
        (current.start_sec, current.start_sec)
    }
}

/// Where the barline goes for a pointer at `pointer_sec`, keeping the point that was grabbed.
pub fn dragged_start(pointer_sec: f64, grab_offset_sec: f64, limits: (f64, f64)) -> f64 {
    (pointer_sec - grab_offset_sec).max(limits.0).min(limits.1)
}

#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/ui/grid/drag.rs"]
mod tests;
