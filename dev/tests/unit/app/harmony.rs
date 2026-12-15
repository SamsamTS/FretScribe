use super::*;
use fretscribe_analysis::harmony::Downbeat;
use fretscribe_core::testkit;

#[test]
fn points_are_the_pins_and_the_ends_of_locked_measures_in_audio_time() {
    let mut p = testkit::project(8.0);
    p.tracks[0].offset_sec = 0.5;
    p.harmony.pins = vec![1.0];
    p.measures[1].locked = true;
    assert_eq!(points(&p), [1.0, p.measures[1].start_sec - 0.5, p.measures[2].start_sec - 0.5]);
}

#[test]
fn units_are_the_beats_of_the_grid_in_audio_time() {
    let mut p = testkit::project(4.0);
    p.tracks[0].offset_sec = 1.0;
    let u = units(&p, 3.0);
    assert_eq!(u.bar_starts.first(), Some(&0));
    assert!(u.beats.iter().all(|t| (0.0..=3.0).contains(t)), "{:?}", u.beats);
    assert!(u.beats.windows(2).all(|w| w[0] < w[1]));
}

#[test]
fn analysed_downbeats_become_the_measures_on_the_shared_timeline() {
    let downbeat = |time_sec| Downbeat { beat_index: 0, time_sec, confidence: 0.5 };
    let result = HarmonyResult { downbeats: [0.25, 2.0, 4.5, 6.5].map(downbeat).to_vec(), ..HarmonyResult::default() };
    let six_eight = TimeSignature::new(6, 8);
    let grid = grid_of(&result, Some(six_eight), 0.5).unwrap();
    assert_eq!(grid.measures.iter().map(|m| m.start_sec).collect::<Vec<_>>(), [0.75, 2.5, 5.0, 7.0]);
    assert!(grid.measures.iter().all(|m| m.time_sig == six_eight && !m.anchored));
    // Three quarters in 2.5 s for the second bar; the last one lasts like it.
    assert!((grid.measures[1].tempo_bpm - 72.0).abs() < 1e-9);
    assert_eq!(grid.measures[3].tempo_bpm, grid.measures[2].tempo_bpm);
    assert!(grid_of(&HarmonyResult::default(), Some(six_eight), 0.0).is_none());
}
