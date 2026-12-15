use super::*;
use fretscribe_core::{Chord, Key, Quality};

/// Beats one second apart from 1 s: C, C (low confidence), no chord, C; two measures of two beats.
fn beats() -> Vec<BeatHarmony> {
    let c = Chord { root: 0, quality: Quality::Maj };
    [(Some(c), 0.9), (Some(c), 0.3), (None, 0.8), (Some(c), 0.7)]
        .into_iter()
        .enumerate()
        .map(|(i, (chord, confidence))| BeatHarmony { time_sec: i as f64 + 1.0, chord, chord_confidence: confidence, key: Key::default(), key_confidence: 0.6, alternatives: [(c, 0.0); 3] })
        .collect()
}

fn labels(units: &[Unit]) -> Vec<&str> {
    units.iter().map(|u| u.label.as_str()).collect()
}

#[test]
fn equal_values_merge_and_keep_each_confidence() {
    let h = LaneHarmony::new(&beats(), &[0, 2], &Harmony::default());
    assert_eq!(labels(&h.chords), ["C", "C", "N", "C"]);
    assert_eq!(blocks(&h.chords), [0..2, 2..3, 3..4]);
    assert_eq!(h.chords[..2].iter().map(|u| u.confidence).collect::<Vec<_>>(), [0.9, 0.3]);
    assert_eq!(labels(&h.keys), ["C major", "C major"]);
    assert_eq!(blocks(&h.keys).first(), Some(&(0..2)));
    assert_eq!((h.keys[0].from, h.keys[0].to, h.keys[1].to), (1.0, 3.0, 5.0));
}

#[test]
fn edits_apply_to_the_unit_holding_them_even_unknown_text() {
    let mut edits = Harmony::default();
    edits.set_chord_edit((2.0, 3.0), Some("c".into()));
    edits.set_chord_edit((3.0, 4.0), Some("Cmaj9/E".into()));
    edits.set_key_edit((3.0, 5.0), Some(Key { tonic: 9, minor: true }));
    let h = LaneHarmony::new(&beats(), &[0, 2], &edits);
    assert_eq!(labels(&h.chords), ["C", "C", "Cmaj9/E", "C"]);
    assert_eq!((h.chords[1].confidence, h.chords[1].edited, h.chords[0].edited), (1.0, true, false));
    assert_eq!(labels(&h.keys), ["C major", "A minor"]);
    edits.set_chord_edit((3.0, 4.0), None);
    assert_eq!(labels(&LaneHarmony::new(&beats(), &[0, 2], &edits).chords)[2], "N");
}

#[test]
fn labels_stay_in_the_visible_part() {
    assert_eq!(label_left((10.0, 500.0), (0.0, 800.0), 30.0), Some(14.0));
    assert_eq!(label_left((-900.0, 2000.0), (100.0, 800.0), 30.0), Some(104.0), "a block wider than the view");
    assert_eq!(label_left((10.0, 30.0), (0.0, 800.0), 30.0), None);
    assert_eq!(label_left((-500.0, 120.0), (100.0, 800.0), 30.0), None, "only a sliver left");
}

#[test]
fn a_time_finds_its_unit_inside_a_block() {
    let h = LaneHarmony::new(&beats(), &[0, 2], &Harmony::default());
    assert_eq!(unit_at(&h.chords, 2.5), Some(1));
    assert_eq!((unit_at(&h.chords, 0.5), unit_at(&h.chords, 5.0)), (None, None));
}

#[test]
fn the_margin_is_even_around_the_line_between_two_blocks() {
    for ppp in [1.0_f32, 1.5, 2.0] {
        for width in [1.0_f32, 2.0] {
            for x in [100.0_f32, 100.3, 100.5, 100.7, 257.25] {
                let (end, start) = (edge_x(x, width, ppp, 2.0, false), edge_x(x, width, ppp, 2.0, true));
                let line_left = (x * ppp - width / 2.0).round();
                let (before, after) = (line_left - end * ppp, start * ppp - (line_left + width));
                assert!((before - 2.0).abs() < 1e-3 && (after - 2.0).abs() < 1e-3, "{ppp} {width} {x}: {before} {after}");
            }
        }
    }
}
