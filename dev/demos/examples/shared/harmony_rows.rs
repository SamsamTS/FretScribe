//! Turns a harmony result into the blocks of the demo's rows (also tested from `dev/tests`).

use fretscribe_analysis::harmony::{chord_label, key_label, HarmonyResult};

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub from: f64,
    pub to: f64,
    /// Empty when the block repeats the chord before it.
    pub label: String,
    pub confidence: f32,
    /// No chord, or confidence under the threshold.
    pub grey: bool,
    /// First beat of the block.
    pub beat: usize,
}

/// End of beat `i`; the last one lasts as long as the one before.
fn end_of(result: &HarmonyResult, i: usize) -> f64 {
    let beats = &result.beats;
    beats.get(i + 1).map_or_else(|| beats[i].time_sec + if i > 0 { beats[i].time_sec - beats[i - 1].time_sec } else { 0.5 }, |b| b.time_sec)
}

/// One block per beat.
pub fn chord_blocks(result: &HarmonyResult, threshold: f32) -> Vec<Block> {
    let beats = &result.beats;
    (0..beats.len())
        .map(|i| {
            let b = &beats[i];
            let repeated = i > 0 && beats[i - 1].chord == b.chord;
            Block {
                from: b.time_sec,
                to: end_of(result, i),
                label: if repeated { String::new() } else { b.chord.map_or_else(|| "N".to_owned(), |c| chord_label(c, b.key)) },
                confidence: b.chord_confidence,
                grey: b.chord.is_none() || b.chord_confidence < threshold,
                beat: i,
            }
        })
        .collect()
}

/// One block per stretch of the same key, with its mean confidence.
pub fn key_blocks(result: &HarmonyResult, threshold: f32) -> Vec<Block> {
    let mut start = 0;
    result
        .beats
        .chunk_by(|a, b| a.key == b.key)
        .map(|run| {
            let beat = start;
            start += run.len();
            let confidence = run.iter().map(|b| b.key_confidence).sum::<f32>() / run.len() as f32;
            Block {
                from: run[0].time_sec,
                to: end_of(result, start - 1),
                label: key_label(run[0].key),
                confidence,
                grey: confidence < threshold,
                beat,
            }
        })
        .collect()
}
