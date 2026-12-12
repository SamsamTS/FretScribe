//! Scores `analysis::harmony` against hand-made ground truth.
//!
//! cargo run --release -p fretscribe-demos --example harmony_eval -- audio.mp3
//!   [--project p.fretscribe] [--chart chart.txt] [--bpm-range 53-73] [--bpm 55] [--meter 4/4] [--list]
//!
//! `--project` scores the downbeats against its hand-placed measures. `--chart` scores the chords:
//! one line of text per group of measures, measures split by `|`, one token per beat (`.` holds,
//! `N` is no chord). Measures are matched to the found downbeats, so those must be right.

use std::collections::BTreeMap;
use std::path::Path;

use fretscribe_analysis::harmony::{analyse_harmony, chord_label, key_label, HarmonyOptions, HarmonyResult, Key, MeterHint};
use fretscribe_core::{persist::load_project, TimeSignature};

/// Seconds; hand placement is not exact.
const TOLERANCE: f64 = 0.2;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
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
    let audio = fretscribe_audio::decode_file(args.first().ok_or("audio file")?)?;
    let result = analyse_harmony(&audio.mono, audio.sample_rate, &opts);
    let list = args.iter().any(|a| a == "--list");
    if let Some(path) = value("--project") {
        downbeats(&result, path, list)?;
    }
    if let Some(path) = value("--chart") {
        chords(&result, &std::fs::read_to_string(path)?, list);
    }
    Ok(())
}

fn downbeats(result: &HarmonyResult, project: &str, list: bool) -> Result<(), Box<dyn std::error::Error>> {
    let measures = load_project(Path::new(project))?.project.measures;
    // Only the measures placed by hand: the generated tail after them is not ground truth.
    let truth: Vec<f64> = measures.iter().take(measures.iter().rposition(|m| m.anchored).map_or(measures.len(), |i| i + 2)).map(|m| m.start_sec).collect();
    let end = truth.last().copied().unwrap_or(0.0) + TOLERANCE;
    let found: Vec<f64> = result.downbeats.iter().map(|d| d.time_sec).filter(|&t| t <= end).collect();
    let near = |list: &[f64], t: f64| list.iter().map(|x| x - t).min_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or(f64::INFINITY);
    let hits = truth.iter().filter(|&&t| near(&found, t).abs() <= TOLERANCE).count();
    let correct = found.iter().filter(|&&t| near(&truth, t).abs() <= TOLERANCE).count();
    let tempo: Vec<String> = result.tempo_curve.iter().step_by((result.tempo_curve.len() / 16).max(1)).map(|c| format!("{:.0}", c.1)).collect();
    println!(
        "downbeats: {hits}/{} found, {correct}/{} correct | meter {} | {} beats, bpm {}",
        truth.len(), found.len(),
        result.meter.first().map_or_else(|| "?".into(), |m| format!("{}/{} {:.2}", m.sig.numerator, m.sig.denominator, m.confidence)),
        result.beats.len(), tempo.join(" ")
    );
    if list {
        for (i, &t) in truth.iter().enumerate() {
            let sure = result.downbeats.iter().min_by(|a, b| (a.time_sec - t).abs().total_cmp(&(b.time_sec - t).abs())).map_or(0.0, |d| d.confidence);
            println!("{:3} {t:7.2}  downbeat {:+.2} ({sure:.2})", i + 1, near(&found, t));
        }
    }
    Ok(())
}

/// The chart's chords, one per beat, grouped by measure.
fn parse(chart: &str) -> Vec<Vec<String>> {
    let mut current = "N".to_owned();
    chart
        .lines()
        .flat_map(|line| line.split('|'))
        .map(|measure| {
            let tokens: Vec<&str> = measure.split_whitespace().collect();
            (0..4)
                .map(|i| {
                    if let Some(&t) = tokens.get(i).filter(|&&t| t != ".") {
                        current = t.to_owned();
                    }
                    current.clone()
                })
                .collect()
        })
        .collect()
}

/// `C#7` -> `C#`, `C#m7` -> `C#m`.
fn triad(name: &str) -> &str {
    name.trim_end_matches('7').trim_end_matches("maj")
}

fn root(name: &str) -> &str {
    &name[..if name.get(1..2) == Some("#") { 2 } else { 1.min(name.len()) }]
}

fn chords(result: &HarmonyResult, chart: &str, list: bool) {
    let measures = parse(chart);
    // Spelled with sharps whatever the key, to match the chart.
    let sharps = Key { tonic: 4, minor: false };
    let names: Vec<String> = result.beats.iter().map(|b| b.chord.map_or_else(|| "N".into(), |c| chord_label(c, sharps))).collect();
    let starts: Vec<usize> = result.downbeats.iter().map(|d| d.beat_index).collect();
    let pairs = |offset: isize| {
        let (starts, names) = (&starts, &names);
        measures.iter().enumerate().filter_map(move |(m, beats)| starts.get(usize::try_from(m as isize + offset).ok()?).map(|&s| (m, beats, s))).flat_map(
            move |(m, beats, s)| beats.iter().enumerate().filter_map(move |(i, want)| names.get(s + i).map(|got| (m, want.as_str(), got.as_str(), s + i))),
        )
    };
    let exact = |offset| pairs(offset).filter(|p| triad(p.1) == triad(p.2)).count();
    // The first found downbeat may be a measure or two away from the chart's first.
    let offset = (-3..=3).max_by_key(|&o| exact(o)).unwrap_or(0);
    let all: Vec<_> = pairs(offset).collect();
    let share = |n: usize| 100.0 * n as f64 / all.len().max(1) as f64;
    let sure = |right: bool| {
        let v: Vec<f32> = all.iter().filter(|p| (triad(p.1) == triad(p.2)) == right).map(|p| result.beats[p.3].chord_confidence).collect();
        v.iter().sum::<f32>() / v.len().max(1) as f32
    };
    let key = result.beats.get(result.beats.len() / 2).map_or_else(String::new, |b| key_label(b.key));
    println!(
        "chords: {:.1}% exact, {:.1}% right root, of {} beats (measure offset {offset}) | confidence right {:.2} wrong {:.2} | key mid-song {key}",
        share(exact(offset)), share(all.iter().filter(|p| root(p.1) == root(p.2)).count()), all.len(), sure(true), sure(false)
    );
    let mut wrong = BTreeMap::new();
    for p in all.iter().filter(|p| triad(p.1) != triad(p.2)) {
        *wrong.entry((p.1, p.2)).or_insert(0) += 1;
    }
    let mut wrong: Vec<_> = wrong.into_iter().collect();
    wrong.sort_by_key(|w| std::cmp::Reverse(w.1));
    println!("want>got {}", wrong.iter().take(14).map(|((w, g), n)| format!("{w}>{g}:{n}")).collect::<Vec<_>>().join(" "));
    if list {
        for (m, beats) in measures.iter().enumerate() {
            let got: Vec<&str> = all.iter().filter(|p| p.0 == m).map(|p| p.2).collect();
            println!("{:3}  {:20} | {}", m + 1, beats.join(" "), got.join(" "));
        }
    }
}
