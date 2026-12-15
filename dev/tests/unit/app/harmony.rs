use super::*;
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
