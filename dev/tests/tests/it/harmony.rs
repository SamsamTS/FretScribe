use std::f64::consts::TAU;

use fretscribe_analysis::beatfit::synth::Lcg;
use fretscribe_analysis::beatfit::{detect_onsets, estimate_tempo, fit_measures, onset_envelope};
use fretscribe_analysis::harmony::*;
use fretscribe_core::{generate_measures, TimeSignature};

const RATE: u32 = 22_050;
const LEAD: f64 = 0.3;

fn chord(root: u8, quality: Quality) -> Chord {
    Chord { root, quality }
}

fn tones(quality: Quality) -> &'static [u8] {
    match quality {
        Quality::Maj => &[0, 4, 7],
        Quality::Min => &[0, 3, 7],
        Quality::Dom7 => &[0, 4, 7, 10],
        Quality::Maj7 => &[0, 4, 7, 11],
        Quality::Min7 => &[0, 3, 7, 10],
        Quality::Dim => &[0, 3, 6],
        Quality::Sus4 => &[0, 5, 7],
        Quality::Aug => &[0, 4, 8],
    }
}

/// Beat start times for a tempo given per beat index.
fn beat_times(count: usize, bpm: impl Fn(usize) -> f64) -> Vec<f64> {
    (0..count).scan(LEAD, |t, k| { let now = *t; *t += 60.0 / bpm(k); Some(now) }).collect()
}

struct Song {
    beats: Vec<f64>,
    chords: Vec<Option<Chord>>,
    cents: f64,
    jitter: f64,
    /// Noise hit on every beat, all alike.
    clicks: bool,
    /// Quieter hits splitting each beat into this many parts.
    split: usize,
    /// A low thump every this many beats (0: none).
    kick_every: usize,
    noise: f64,
}

impl Song {
    fn new(beats: Vec<f64>, chord_of: impl Fn(usize) -> Option<Chord>) -> Self {
        let chords = (0..beats.len()).map(chord_of).collect();
        Self { beats, chords, cents: 0.0, jitter: 0.0, clicks: true, split: 1, kick_every: 0, noise: 0.0 }
    }

    fn render(&self) -> Vec<f32> {
        let rate = f64::from(RATE);
        let mut rng = Lcg::new(7);
        let end = self.beats.last().map_or(0.0, |t| t + 1.0);
        let mut out = vec![0.0_f32; (end * rate) as usize];
        for (k, (&at, chord)) in self.beats.iter().zip(&self.chords).enumerate() {
            let at = at + rng.signed(self.jitter);
            let len = self.beats.get(k + 1).map_or(0.8, |next| next - at);
            let first = (at * rate) as usize;
            let mut add = |freq: f64, amp: f64, decay: f64, seconds: f64| {
                for (i, slot) in out.iter_mut().enumerate().skip(first).take((seconds * rate) as usize) {
                    let t = (i - first) as f64 / rate;
                    let attack = (t / 0.005).min(1.0) * ((seconds - t) / 0.02).clamp(0.0, 1.0);
                    *slot += (amp * attack * (TAU * freq * t).sin() * (-t / decay).exp()) as f32;
                }
            };
            if let Some(chord) = chord {
                let hz = |midi: f64| 440.0 * ((midi - 69.0 + self.cents / 100.0) / 12.0).exp2();
                let root = 48.0 + f64::from(chord.root);
                for (n, midi) in std::iter::once(root - 12.0).chain(tones(chord.quality).iter().map(|&t| root + f64::from(t) + 12.0)).enumerate() {
                    for h in 1..=4 {
                        add(hz(midi) * f64::from(h), if n == 0 { 0.12 } else { 0.08 } * 0.5f64.powi(h - 1), 0.6, len);
                    }
                }
            }
            if self.kick_every > 0 && k % self.kick_every == 0 {
                add(60.0, 0.4, 0.08, 0.25);
            }
            if self.clicks {
                let mut noise = Lcg::new(1);
                let burst: Vec<f32> = (0..(0.03 * rate) as usize).map(|i| (noise.signed(0.25) * (-(i as f64) / (0.006 * rate)).exp()) as f32).collect();
                for part in 0..self.split {
                    let start = first + (len * part as f64 / self.split as f64 * rate) as usize;
                    let gain = if part == 0 { 1.0 } else { 0.4 };
                    out.iter_mut().skip(start).zip(&burst).for_each(|(o, b)| *o += gain * b);
                }
            }
        }
        out.iter_mut().for_each(|o| *o += rng.signed(self.noise) as f32);
        out
    }

    fn analyse(&self, opts: &HarmonyOptions) -> HarmonyResult {
        analyse_harmony(&self.render(), RATE, opts)
    }
}

/// Downbeats of `beatfit` alone: a 4/4 grid at the estimated tempo from the first onset, then `fit_measures`.
fn onsets_only(audio: &[f32]) -> Vec<f64> {
    let env = onset_envelope(audio, RATE);
    let bpm = estimate_tempo(&env, (40.0, 110.0)).first().map_or(60.0, |c| c.0);
    let first = detect_onsets(&env).first().copied().unwrap_or(0.0);
    let measures = generate_measures(first, audio.len() as f64 / f64::from(RATE), bpm, TimeSignature::COMMON, &mut 1);
    fit_measures(&env, &measures, 0.5).iter().map(|f| f.new_start_sec).collect()
}

/// `(median, 95th percentile)` distance from each true beat to the nearest found one, seconds.
fn beat_errors(truth: &[f64], result: &HarmonyResult) -> (f64, f64) {
    let mut errors: Vec<f64> = truth
        .iter()
        .map(|t| result.beats.iter().map(|b| (b.time_sec - t).abs()).fold(f64::INFINITY, f64::min))
        .collect();
    errors.sort_by(f64::total_cmp);
    (errors[errors.len() / 2], errors[errors.len() * 95 / 100])
}

/// The found beat nearest to each true beat.
fn at(result: &HarmonyResult, t: f64) -> &BeatHarmony {
    result.beats.iter().min_by(|a, b| (a.time_sec - t).abs().total_cmp(&(b.time_sec - t).abs())).expect("no beats")
}

fn chord_accuracy(song: &Song, result: &HarmonyResult) -> f64 {
    let right = song.beats.iter().zip(&song.chords).filter(|(t, c)| at(result, **t).chord == **c).count();
    right as f64 / song.beats.len() as f64
}

/// Share of the true bar starts that have a downbeat within 70 ms, and share of found downbeats that are true.
fn downbeat_match(truth: &[f64], result: &HarmonyResult) -> (f64, f64) {
    let found: Vec<f64> = result.downbeats.iter().map(|d| d.time_sec).collect();
    let hit = |a: f64, list: &[f64]| list.iter().any(|b| (a - b).abs() < 0.07);
    let recall = truth.iter().filter(|&&t| hit(t, &found)).count();
    let precision = found.iter().filter(|&&t| hit(t, truth)).count();
    (recall as f64 / truth.len().max(1) as f64, precision as f64 / result.downbeats.len().max(1) as f64)
}

const C: u8 = 0;
const D: u8 = 2;
const E: u8 = 4;
const F: u8 = 5;
const G: u8 = 7;
const A: u8 = 9;
const B: u8 = 11;

fn pop(i: usize) -> Chord {
    [chord(C, Quality::Maj), chord(A, Quality::Min), chord(F, Quality::Maj), chord(G, Quality::Maj)][i % 4]
}

fn mixed(i: usize) -> Chord {
    [
        chord(C, Quality::Maj7),
        chord(A, Quality::Min7),
        chord(D, Quality::Min),
        chord(G, Quality::Dom7),
        chord(E, Quality::Min),
        chord(B, Quality::Dim),
        chord(G, Quality::Sus4),
        chord(C, Quality::Maj),
    ][i % 8]
}

fn every_bar(count: usize, bpm: f64, per: usize, of: fn(usize) -> Chord) -> Song {
    Song::new(beat_times(count, |_| bpm), |k| Some(of(k / per)))
}

#[test]
fn chords_per_beat() {
    let auto = HarmonyOptions::default();
    let cases: [(&str, Song, f64); 5] = [
        ("one chord per bar", every_bar(48, 100.0, 4, pop), 0.9),
        ("one chord per beat", every_bar(48, 80.0, 1, pop), 0.8),
        ("mixed qualities", every_bar(64, 90.0, 4, mixed), 0.7),
        ("432 Hz", Song { cents: -31.8, ..every_bar(48, 100.0, 4, pop) }, 0.9),
        ("442 Hz", Song { cents: 7.85, ..every_bar(48, 100.0, 4, pop) }, 0.9),
    ];
    for (name, song, floor) in cases {
        let result = song.analyse(&auto);
        let accuracy = chord_accuracy(&song, &result);
        println!("chords, {name}: {:.0}% ({:+.1} cents)", 100.0 * accuracy, result.reference_cents);
        assert!(accuracy >= floor, "{name}: {accuracy}");
    }
    let shifted = Song::new(beat_times(32, |_| 100.0), |k| Some(chord((pop(k / 4).root + 1) % 12, pop(k / 4).quality)));
    let accuracy = chord_accuracy(&shifted, &shifted.analyse(&auto));
    println!("chords, a semitone up: {:.0}%", 100.0 * accuracy);
    assert!(accuracy >= 0.9);
}

#[test]
fn tempo_hint_text() {
    let parsed = ["", " 120 ", "72-55"].map(str::parse::<TempoHint>);
    assert_eq!(parsed, [Ok(TempoHint::Auto), Ok(TempoHint::Steady(120.0)), Ok(TempoHint::Range(55.0, 72.0))]);
    assert!(["abc", "-5", "60-"].iter().all(|t| t.parse::<TempoHint>().is_err()));
}

#[test]
fn keys_and_modulation() {
    let auto = HarmonyOptions::default();
    let major = every_bar(48, 100.0, 4, pop).analyse(&auto);
    assert!(major.beats.iter().all(|b| b.key == Key { tonic: C, minor: false }), "{:?}", major.beats[0].key);
    let minor_chords = |i: usize| [chord(A, Quality::Min), chord(D, Quality::Min), chord(E, Quality::Dom7), chord(A, Quality::Min)][i % 4];
    let minor = every_bar(48, 100.0, 4, minor_chords).analyse(&auto);
    assert!(minor.beats.iter().all(|b| b.key == Key { tonic: A, minor: true }), "{:?}", minor.beats[0].key);

    let song = Song::new(beat_times(96, |_| 100.0), |k| {
        let c = [chord(C, Quality::Maj), chord(F, Quality::Maj), chord(G, Quality::Dom7), chord(C, Quality::Maj)][k / 4 % 4];
        Some(chord((c.root + if k < 48 { 0 } else { 2 }) % 12, c.quality))
    });
    let result = song.analyse(&auto);
    let change = result.beats.iter().position(|b| b.key.tonic == D).expect("no modulation");
    let time = result.beats[change].time_sec;
    let late = (time - song.beats[48]) / 0.6;
    println!("modulation found {late:+.1} beats from the true one");
    assert!(result.downbeats.iter().any(|d| d.beat_index == change), "keys change at barlines only");
    assert!(late.abs() <= 8.0);
    assert!(result.beats[..change].iter().all(|b| b.key == Key { tonic: C, minor: false }));

    let vague = |i: usize| [chord(C, Quality::Maj), chord(A, Quality::Min)][i % 2];
    let vague = every_bar(48, 100.0, 4, vague).analyse(&auto);
    let mean = |r: &HarmonyResult| r.beats.iter().map(|b| b.key_confidence).sum::<f32>() / r.beats.len() as f32;
    println!("key confidence: clear {:.2}, C/Am only {:.2}", mean(&major), mean(&vague));
    assert!(mean(&vague) < mean(&major));
}

fn curves() -> Vec<(&'static str, Vec<f64>)> {
    let n = 80;
    let ramp = |k: usize| 55.0 + 17.0 * k as f64 / (n - 1) as f64;
    let s = |k: usize| 55.0 + 17.0 / (1.0 + (-(k as f64 - 40.0) / 8.0).exp());
    vec![
        ("constant 96", beat_times(n, |_| 96.0)),
        ("accelerando 55-72", beat_times(n, ramp)),
        ("ritardando 72-55", beat_times(n, |k| ramp(n - 1 - k))),
        ("S-curve", beat_times(n, s)),
        ("rubato +-10%", beat_times(n, |k| 80.0 * (1.0 + 0.1 * (TAU * k as f64 / 16.0).sin()))),
    ]
}

#[test]
fn beats_with_varying_tempo() {
    for (name, truth) in curves() {
        let song = Song { jitter: 0.02, ..Song::new(truth.clone(), |k| Some(pop(k / 4))) };
        let audio = song.render();
        let start = 60.0 / (truth[1] - truth[0]);
        // A steady tempo takes a hint, a changing one a range.
        let bpms = truth.windows(2).map(|w| 60.0 / (w[1] - w[0]));
        let range = bpms.fold((f64::MAX, 0.0_f64), |(lo, hi), b| (lo.min(b * 0.95), hi.max(b * 1.05)));
        let narrow = if name.starts_with("constant") {
            HarmonyOptions { tempo: TempoHint::Steady(start * (1.0 + 0.8 * BPM_TOLERANCE)), ..Default::default() }
        } else {
            HarmonyOptions { tempo: TempoHint::Range(range.0, range.1), ..Default::default() }
        };
        for options in [HarmonyOptions::default(), narrow] {
            let result = analyse_harmony(&audio, RATE, &options);
            let (median, p95) = beat_errors(&truth, &result);
            let curve: f64 = truth.windows(2).map(|w| (result.tempo_curve.iter().min_by(|a, b| (a.0 - w[0]).abs().total_cmp(&(b.0 - w[0]).abs())).map_or(0.0, |p| p.1) / (60.0 / (w[1] - w[0])) - 1.0).abs()).sum::<f64>() / (truth.len() - 1) as f64;
            println!(
                "{name}, {:?}: median {:.0} ms, p95 {:.0} ms, {} of {} beats, curve off {:.1}%",
                options.tempo, 1000.0 * median, 1000.0 * p95, result.beats.len(), truth.len(), 100.0 * curve
            );
            assert!(median < 0.04 && p95 < 0.08, "{name}");
            assert!(curve < 0.08 && result.tempo_hint_matched, "{name}");
        }
    }
}

#[test]
fn tempo_jump_recovers() {
    let truth = beat_times(64, |k| if k < 32 { 80.0 } else { 100.0 });
    let result = Song::new(truth.clone(), |k| Some(pop(k / 4))).analyse(&HarmonyOptions::default());
    let (median, _) = beat_errors(&truth[40..], &result);
    assert!(median < 0.04, "{median}");
}

#[test]
fn downbeats_from_harmony() {
    let auto = HarmonyOptions::default();
    let ramp = |k: usize| 55.0 + 17.0 * k as f64 / 63.0;
    for (name, beats) in [("steady", beat_times(64, |_| 90.0)), ("accelerando", beat_times(64, ramp))] {
        // One pickup beat: bars start at beats 1, 5, 9...
        let song = Song::new(beats.clone(), |k| Some(pop(k.div_ceil(4))));
        let truth: Vec<f64> = beats.iter().skip(1).step_by(4).copied().collect();
        let result = song.analyse(&auto);
        let (recall, precision) = downbeat_match(&truth, &result);
        let confidence = result.downbeats.iter().map(|d| d.confidence).sum::<f32>() / result.downbeats.len() as f32;
        let flat = Song::new(beats.clone(), |_| Some(pop(0))).analyse(&auto);
        let flat_match = downbeat_match(&truth, &flat);
        let flat_confidence = flat.downbeats.iter().map(|d| d.confidence).sum::<f32>() / flat.downbeats.len() as f32;
        println!("downbeats, {name}: recall {recall:.2} precision {precision:.2} confidence {confidence:.2}; no harmony cues: recall {:.2} precision {:.2} confidence {flat_confidence:.2}", flat_match.0, flat_match.1);
        assert_eq!(result.meter[0].sig, TimeSignature::COMMON, "{:?}", result.meter);
        assert!(recall >= 0.9 && precision >= 0.85, "{name}");
        assert!(flat_confidence < confidence - 0.2);
        let grid = onsets_only(&song.render());
        let found = truth.iter().filter(|t| grid.iter().any(|g| (g - **t).abs() < 0.07)).count() as f64 / truth.len() as f64;
        println!("downbeats, {name}, onsets only (beatfit): recall {found:.2}");
        assert!(found < recall - 0.3);
    }
}

/// Busy playing: whole bars have to follow the tempo, with nothing to go by.
#[test]
fn busy_playing_over_a_long_ramp() {
    let bpm = |k: usize| match k {
        0..48 => 60.0,
        48..64 => 60.0 + 20.0 * (k - 48) as f64 / 16.0,
        64..160 => 80.0,
        160..168 => 80.0 - 20.0 * (k - 160) as f64 / 8.0,
        _ => 60.0,
    };
    let song = Song { split: 4, jitter: 0.02, ..Song::new(beat_times(224, bpm), |k| Some(pop(k / 4))) };
    let truth: Vec<f64> = song.beats.iter().step_by(4).copied().collect();
    let (recall, precision) = downbeat_match(&truth, &song.analyse(&HarmonyOptions::default()));
    println!("busy 60-80-60: recall {recall:.2} precision {precision:.2}");
    assert!(recall >= 0.95 && precision >= 0.95);
}

#[test]
fn downbeats_fall_back_to_the_low_band() {
    let song = Song { kick_every: 4, ..Song::new(beat_times(64, |_| 90.0), |_| Some(pop(0))) };
    let truth: Vec<f64> = song.beats.iter().step_by(4).copied().collect();
    let result = song.analyse(&HarmonyOptions::default());
    let (recall, precision) = downbeat_match(&truth, &result);
    println!("downbeats from the kick alone: recall {recall:.2} precision {precision:.2}");
    assert!(recall >= 0.9 && precision >= 0.85);
}

#[test]
fn confidence_is_lower_when_wrong() {
    let song = Song { noise: 0.25, ..every_bar(64, 90.0, 1, mixed) };
    let result = song.analyse(&HarmonyOptions::default());
    let (mut right, mut wrong) = (Vec::new(), Vec::new());
    for (t, c) in song.beats.iter().zip(&song.chords) {
        let b = at(&result, *t);
        if b.chord == *c { &mut right } else { &mut wrong }.push(b.chord_confidence);
    }
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len().max(1) as f32;
    println!("noisy, per beat: {} right at {:.2}, {} wrong at {:.2}", right.len(), mean(&right), wrong.len(), mean(&wrong));
    assert!(wrong.len() > 4 && right.len() > 4, "not a useful mix");
    assert!(mean(&wrong) < mean(&right) - 0.05);
}

#[test]
fn meters() {
    let auto = HarmonyOptions::default();
    let three = every_bar(48, 100.0, 3, pop).analyse(&auto);
    println!("3/4 candidates: {:?}", three.meter);
    assert_eq!(three.meter[0].sig, TimeSignature::new(3, 4));
    let two_bars = every_bar(64, 100.0, 8, pop).analyse(&auto);
    println!("chords every two bars: {:?}", two_bars.meter);
    assert_eq!(two_bars.meter[0].sig, TimeSignature::COMMON);

    let compound = Song { split: 3, ..every_bar(64, 70.0, 2, pop) }.analyse(&auto);
    println!("6/8 candidates: {:?}", compound.meter);
    assert_eq!(compound.meter[0].sig, TimeSignature::new(6, 8));

    let fixed = HarmonyOptions { meter: MeterHint::Fixed(TimeSignature::new(6, 8)), ..Default::default() };
    assert_eq!(every_bar(32, 80.0, 2, pop).analyse(&fixed).meter.len(), 1);
}

#[test]
fn degenerate_input() {
    let auto = HarmonyOptions::default();
    let empty_or_vague = |r: &HarmonyResult| r.beats.iter().all(|b| b.chord.is_none() || b.chord_confidence < 0.5);
    for audio in [Vec::new(), vec![0.0; 100], vec![0.0; RATE as usize * 10]] {
        assert!(empty_or_vague(&analyse_harmony(&audio, RATE, &auto)));
    }
    let mut rng = Lcg::new(3);
    let noise: Vec<f32> = (0..RATE * 10).map(|_| rng.signed(0.3) as f32).collect();
    assert!(empty_or_vague(&analyse_harmony(&noise, RATE, &auto)));
    let drums = Song::new(beat_times(32, |_| 100.0), |_| None).analyse(&auto);
    assert!(empty_or_vague(&drums), "{:?}", drums.beats.first());

    let song = every_bar(48, 100.0, 4, pop);
    let off = song.analyse(&HarmonyOptions { tempo: TempoHint::Steady(150.0), ..Default::default() });
    assert!(!off.tempo_hint_matched);
    assert!(off.tempo_curve.iter().skip(4).all(|p| (p.1 / 150.0 - 1.0).abs() < 0.12), "{:?}", &off.tempo_curve[..8]);
    let region = song.analyse(&HarmonyOptions { region: Some((5.0, 15.0)), ..Default::default() });
    assert!(!region.beats.is_empty() && region.beats.iter().all(|b| (5.0..15.1).contains(&b.time_sec)));
    for b in &off.beats {
        assert!(b.chord_confidence.is_finite() && b.key_confidence.is_finite() && b.time_sec.is_finite());
    }
}

#[test]
fn user_points() {
    let song = every_bar(48, 100.0, 4, pop);
    // Measure 1 starts where the user set it, even a beat away from where the music suggests it.
    let set = song.beats[5];
    let anchored = song.analyse(&HarmonyOptions { first_downbeat: Some(set), ..Default::default() });
    assert!((anchored.downbeats[0].time_sec - set).abs() < 0.01, "{:?}", anchored.downbeats.first());
    // Points along the song hold all the way, here each a beat after the true downbeat.
    let pins: Vec<f64> = [13, 25, 37].map(|i| song.beats[i]).to_vec();
    let pinned = song.analyse(&HarmonyOptions { barlines: pins.clone(), ..Default::default() });
    for p in pins {
        assert!(pinned.downbeats.iter().any(|d| (d.time_sec - p).abs() < 0.01), "{p} {:?}", pinned.downbeats);
    }
}

#[test]
fn labels() {
    let flat = Key { tonic: F, minor: false };
    assert_eq!(chord_label(chord(10, Quality::Dom7), flat), "Bb7");
    assert_eq!(chord_label(chord(6, Quality::Dim), Key { tonic: G, minor: false }), "F#dim");
    assert_eq!(chord_label(chord(A, Quality::Min), Key::default()), "Am");
}

#[path = "../../../demos/examples/shared/harmony_rows.rs"]
mod rows;

#[test]
fn demo_rows() {
    let beat = |time_sec, root, confidence| BeatHarmony {
        time_sec,
        chord: (root < 12).then(|| chord(root, Quality::Maj)),
        chord_confidence: confidence,
        key: Key::default(),
        key_confidence: confidence,
        alternatives: [(chord(C, Quality::Min), 0.0); 3],
    };
    let result = HarmonyResult { beats: vec![beat(1.0, C, 0.9), beat(2.0, C, 0.3), beat(3.5, 12, 0.9)], ..Default::default() };
    let chords = rows::chord_blocks(&result, 0.5);
    assert_eq!(chords.iter().map(|b| (b.label.as_str(), b.grey)).collect::<Vec<_>>(), [("C", false), ("", true), ("N", true)]);
    assert_eq!((chords[2].from, chords[2].to), (3.5, 5.0));
    let keys = rows::key_blocks(&result, 0.8);
    assert_eq!(keys.len(), 1);
    assert_eq!((keys[0].from, keys[0].to, keys[0].grey, keys[0].beat), (1.0, 5.0, true, 0));
}
