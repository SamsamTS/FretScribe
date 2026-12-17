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
    let grid = grid_of(&result, Some(six_eight), 0.5, TempoHint::Auto).unwrap();
    assert_eq!(grid.iter().map(|m| m.start_sec).collect::<Vec<_>>(), [0.75, 2.5, 5.0, 7.0]);
    assert!(grid.iter().all(|m| m.time_sig == six_eight));
    // Three quarters in 2.5 s for the second bar; the last one lasts like it.
    assert!((grid[1].tempo_bpm - 72.0).abs() < 1e-9);
    assert_eq!(grid[3].tempo_bpm, grid[2].tempo_bpm);
    assert!(grid_of(&HarmonyResult::default(), Some(six_eight), 0.0, TempoHint::Auto).is_none());
}

#[test]
fn measured_tempos_are_snapped_to_the_hint_or_to_rounded_groups_without_moving_the_barlines() {
    // Bars of 4 beats lasting 2.6 s (92.3 BPM) four times, then 3.3 s (72.7 BPM) twice.
    let times = [0.0, 2.6, 5.2, 7.8, 10.4, 13.7, 17.0, 20.3];
    let downbeat = |time_sec| Downbeat { beat_index: 0, time_sec, confidence: 0.5 };
    let result = HarmonyResult { downbeats: times.map(downbeat).to_vec(), ..HarmonyResult::default() };
    let tempos = |hint| grid_of(&result, Some(TimeSignature::COMMON), 0.0, hint).unwrap().iter().map(|m| m.tempo_bpm).collect::<Vec<_>>();
    assert_eq!(tempos(TempoHint::Steady(94.0)), [94.0, 94.0, 94.0, 94.0, 73.0, 73.0, 73.0, 73.0]);
    assert_eq!(tempos(TempoHint::Auto), [92.0, 92.0, 92.0, 92.0, 73.0, 73.0, 73.0, 73.0]);
    let grid = grid_of(&result, Some(TimeSignature::COMMON), 0.0, TempoHint::Steady(94.0)).unwrap();
    assert_eq!(grid.iter().map(|m| m.start_sec).collect::<Vec<_>>(), times);
    assert!(grid[1].anchored && !grid[0].anchored);
}
