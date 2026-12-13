//! Scores `analysis::harmony` against hand-made ground truth.
//!
//! cargo run --release -p fretscribe-demos --example harmony_eval -- audio.mp3
//!   [--project p.fretscribe] [--chart chart.txt | --lab chords.lab] [--bpm-range 60-90] [--bpm 70] [--meter 4/4] [--first 0.5] [--pin 30,60] [--list]
//!
//! `--project` scores the downbeats against its hand-placed measures (or a text file of barline times). `--chart` scores the chords:
//! one line of text per group of measures, measures split by `|`, one token per beat (`.` holds,
//! `N` is no chord). Measures are matched to the found downbeats, so those must be right.
//! `--lab` scores them against timestamped `start end chord` lines, one vote per beat.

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
    if let Some(sec) = value("--first") {
        opts.first_downbeat = Some(sec.parse()?);
    }
    if let Some(list) = value("--pin") {
        opts.barlines = list.split(',').map(str::parse).collect::<Result<_, _>>()?;
    }
    let audio = fretscribe_audio::decode_file(args.first().ok_or("audio file")?)?;
    let result = analyse_harmony(&audio.mono, audio.sample_rate, &opts);
    let list = args.iter().any(|a| a == "--list");
    let keys: Vec<String> = result.beats.chunk_by(|a, b| a.key == b.key).map(|run| format!("{:.0}s {}", run[0].time_sec, key_label(run[0].key))).collect();
    println!("keys: {}", keys.join(", "));
    if let Some(path) = value("--project") {
        downbeats(&result, path, list)?;
    }
    if let Some(path) = value("--chart") {
        chart_chords(&result, &std::fs::read_to_string(path)?, list);
    }
    if let Some(path) = value("--lab") {
        lab_chords(&result, &std::fs::read_to_string(path)?, list);
    }
    Ok(())
}

fn downbeats(result: &HarmonyResult, project: &str, list: bool) -> Result<(), Box<dyn std::error::Error>> {
    let truth: Vec<f64> = if project.ends_with(".fretscribe") {
        let measures = load_project(Path::new(project))?.project.measures;
        // Only the measures placed by hand: the generated tail after them is not ground truth.
        measures.iter().take(measures.iter().rposition(|m| m.anchored).map_or(measures.len(), |i| i + 2)).map(|m| m.start_sec).collect()
    } else {
        std::fs::read_to_string(project)?.lines().map(str::parse).collect::<Result<_, _>>()?
    };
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

/// The found chord of each beat, spelled with sharps whatever the key, to match the ground truth.
fn names(result: &HarmonyResult) -> Vec<String> {
    let sharps = Key { tonic: 4, minor: false };
    result.beats.iter().map(|b| b.chord.map_or_else(|| "N".into(), |c| chord_label(c, sharps))).collect()
}

/// One compared beat: the true chord, the found one, its index.
type Pair<'a> = (&'a str, &'a str, usize);

fn exact(pairs: &[Pair]) -> usize {
    pairs.iter().filter(|p| triad(p.0) == triad(p.1)).count()
}

fn report(result: &HarmonyResult, all: &[Pair], offset: String) {
    let share = |n: usize| 100.0 * n as f64 / all.len().max(1) as f64;
    let sure = |right: bool| {
        let v: Vec<f32> = all.iter().filter(|p| (triad(p.0) == triad(p.1)) == right).map(|p| result.beats[p.2].chord_confidence).collect();
        v.iter().sum::<f32>() / v.len().max(1) as f32
    };
    println!(
        "chords: {:.1}% triad, {:.1}% with sevenths, {:.1}% right root, of {} beats ({offset}) | confidence right {:.2} wrong {:.2}",
        share(exact(all)), share(all.iter().filter(|p| p.0 == p.1).count()), share(all.iter().filter(|p| root(p.0) == root(p.1)).count()), all.len(), sure(true), sure(false)
    );
    let mut wrong = BTreeMap::new();
    for p in all.iter().filter(|p| triad(p.0) != triad(p.1)) {
        *wrong.entry((p.0, p.1)).or_insert(0) += 1;
    }
    let mut wrong: Vec<_> = wrong.into_iter().collect();
    wrong.sort_by_key(|w| std::cmp::Reverse(w.1));
    println!("want>got {}", wrong.iter().take(14).map(|((w, g), n)| format!("{w}>{g}:{n}")).collect::<Vec<_>>().join(" "));
}

fn chart_chords(result: &HarmonyResult, chart: &str, list: bool) {
    let measures = parse(chart);
    let names = names(result);
    let starts: Vec<usize> = result.downbeats.iter().map(|d| d.beat_index).collect();
    let pairs = |offset: isize, m: usize| -> Vec<Pair> {
        let start = usize::try_from(m as isize + offset).ok().and_then(|i| starts.get(i));
        start.map_or_else(Vec::new, |&s| measures[m].iter().enumerate().filter_map(|(i, want)| names.get(s + i).map(|got| (want.as_str(), got.as_str(), s + i))).collect())
    };
    let all = |offset| (0..measures.len()).flat_map(|m| pairs(offset, m)).collect::<Vec<_>>();
    // The first found downbeat may be a measure or two away from the chart's first.
    let offset = (-3..=3).max_by_key(|&o| exact(&all(o))).unwrap_or(0);
    report(result, &all(offset), format!("measure offset {offset}"));
    if list {
        for (m, beats) in measures.iter().enumerate() {
            let got: Vec<&str> = pairs(offset, m).iter().map(|p| p.1).collect();
            println!("{:3}  {:20} | {}", m + 1, beats.join(" "), got.join(" "));
        }
    }
}

/// Harte `Bb:min7/5` -> `A#m7`; inversions and added sixths count as the plain chord.
fn harte(label: &str) -> String {
    let label = label.split(['/', '(']).next().unwrap_or("N");
    let (note, quality) = label.split_once(':').unwrap_or((label, "maj"));
    let Some(natural) = note.chars().next().and_then(|c| "C.D.EF.G.A.B".find(c)) else { return "N".into() };
    let pc = note.chars().skip(1).fold(natural + 12, |pc, c| if c == '#' { pc + 1 } else { pc - 1 }) % 12;
    let suffix = match quality {
        q if q.starts_with("min7") => "m7",
        q if q.starts_with("min") => "m",
        q if q.starts_with("maj7") => "maj7",
        q if q.starts_with('7') || q.starts_with('9') => "7",
        q if q.starts_with("dim") || q.starts_with("hdim") => "dim",
        q if q.starts_with("aug") => "aug",
        q if q.starts_with("sus4") => "sus4",
        _ => "",
    };
    format!("{}{suffix}", ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"][pc])
}

fn lab_chords(result: &HarmonyResult, lab: &str, list: bool) {
    let truth: Vec<(f64, f64, String)> = lab
        .lines()
        .filter_map(|line| {
            let mut f = line.split_whitespace();
            Some((f.next()?.parse().ok()?, f.next()?.parse().ok()?, harte(f.next()?)))
        })
        .collect();
    let names = names(result);
    let all = |shift: f64| {
        let spans = result.beats.windows(2).map(|b| (b[0].time_sec + shift, b[1].time_sec + shift));
        let overlap = |(a, b): (f64, f64), t: &(f64, f64, String)| t.1.min(b) - t.0.max(a);
        spans
            .enumerate()
            .filter_map(|(i, span)| {
                let want = truth.iter().max_by(|x, y| overlap(span, x).total_cmp(&overlap(span, y)))?;
                (overlap(span, want) > 0.0).then(|| (want.2.as_str(), names[i].as_str(), i))
            })
            .collect::<Vec<Pair>>()
    };
    // The recording may not start where the annotated one did.
    let shift = (-40..=40).map(|i| f64::from(i) * 0.05).max_by_key(|&s| (exact(&all(s)), -(s.abs() * 100.0) as i64)).unwrap_or(0.0);
    report(result, &all(shift), format!("time shift {shift:+.2} s"));
    if list {
        for (want, got, i) in all(shift) {
            println!("{:7.2}  {want:6} {got}", result.beats[i].time_sec);
        }
    }
}
