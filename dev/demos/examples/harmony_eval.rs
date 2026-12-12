//! Scores `analysis::harmony` against the hand-placed measures of a project.
//!
//! cargo run --release -p fretscribe-demos --example harmony_eval -- project.fretscribe audio.mp3
//!   [--bpm-range 53-73] [--bpm 55] [--meter 4/4] [--list]

use std::path::Path;

use fretscribe_analysis::harmony::{analyse_harmony, HarmonyOptions, MeterHint};
use fretscribe_core::{persist::load_project, TimeSignature};

/// Seconds; hand placement is not exact.
const TOLERANCE: f64 = 0.2;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (project, audio) = (args.first().ok_or("project")?, args.get(1).ok_or("audio")?);
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1));
    let split = |v: &String, at: char| v.split_once(at).map(|(a, b)| (a.to_owned(), b.to_owned()));
    let mut opts = HarmonyOptions::default();
    if let Some((lo, hi)) = value("--bpm-range").and_then(|v| split(v, '-')) {
        opts.bpm_range = Some((lo.parse()?, hi.parse()?));
    }
    if let Some(bpm) = value("--bpm") {
        opts.bpm_hint = Some(bpm.parse()?);
    }
    if let Some((n, d)) = value("--meter").and_then(|v| split(v, '/')) {
        opts.meter = MeterHint::Fixed(TimeSignature::new(n.parse()?, d.parse()?));
    }

    let measures = load_project(Path::new(project))?.project.measures;
    // Only the measures placed by hand: the generated tail after them is not ground truth.
    let truth: Vec<f64> = measures.iter().take(measures.iter().rposition(|m| m.anchored).map_or(measures.len(), |i| i + 2)).map(|m| m.start_sec).collect();
    let audio = fretscribe_audio::decode_file(audio)?;
    let result = analyse_harmony(&audio.mono, audio.sample_rate, &opts);

    let end = truth.last().copied().unwrap_or(0.0) + TOLERANCE;
    let found: Vec<f64> = result.downbeats.iter().map(|d| d.time_sec).filter(|&t| t <= end).collect();
    let near = |list: &[f64], t: f64| list.iter().map(|x| x - t).min_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or(f64::INFINITY);
    let hits = truth.iter().filter(|&&t| near(&found, t).abs() <= TOLERANCE).count();
    let correct = found.iter().filter(|&&t| near(&truth, t).abs() <= TOLERANCE).count();
    let beats: Vec<f64> = result.beats.iter().map(|b| b.time_sec).collect();
    let on_beat = truth.iter().filter(|&&t| near(&beats, t).abs() <= TOLERANCE).count();
    let tempo: Vec<String> = result.tempo_curve.iter().step_by((result.tempo_curve.len() / 16).max(1)).map(|c| format!("{:.0}", c.1)).collect();
    println!(
        "downbeats: {hits}/{} found, {correct}/{} correct | a beat on {on_beat}/{} barlines | meter {} | {} beats, bpm {}",
        truth.len(), found.len(), truth.len(),
        result.meter.first().map_or_else(|| "?".into(), |m| format!("{}/{} {:.2}", m.sig.numerator, m.sig.denominator, m.confidence)),
        beats.len(), tempo.join(" ")
    );
    if args.iter().any(|a| a == "--list") {
        for (i, &t) in truth.iter().enumerate() {
            let bar = beats.iter().filter(|&&b| b >= t - TOLERANCE && b < truth.get(i + 1).map_or(t + 3.0, |n| n - TOLERANCE)).count();
            let sure = result.downbeats.iter().min_by(|a, b| (a.time_sec - t).abs().total_cmp(&(b.time_sec - t).abs())).map_or(0.0, |d| d.confidence);
            println!("{:3} {t:7.2}  downbeat {:+.2} ({sure:.2})  beat {:+.2}  beats in bar {bar}", i + 1, near(&found, t), near(&beats, t));
        }
    }
    Ok(())
}
