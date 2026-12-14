use super::*;

fn chord(root: u8, quality: Quality) -> Option<Chord> {
    Some(Chord { root, quality })
}

#[test]
fn chords_parse_as_their_labels_show() {
    let key = Key { tonic: 5, minor: false };
    for tonic in 0..12 {
        for &(quality, _) in &SUFFIXES {
            let c = Chord { root: tonic, quality };
            assert_eq!(parse_chord(&chord_label(c, key)), Some(Some(c)));
        }
    }
    assert_eq!(parse_chord(" F#dim "), Some(chord(6, Quality::Dim)));
    assert_eq!(parse_chord("Gbm7"), Some(chord(6, Quality::Min7)));
    assert_eq!(parse_chord("bb"), Some(chord(10, Quality::Maj)));
    assert_eq!(parse_chord("N"), Some(None));
    for bad in ["", "H", "Cmajor7th", "7"] {
        assert_eq!(parse_chord(bad), None, "{bad}");
    }
}

#[test]
fn keys_parse_in_their_forms() {
    let am = Some(Key { tonic: 9, minor: true });
    assert_eq!(parse_key("A minor"), am);
    assert_eq!(parse_key("Am"), am);
    assert_eq!(parse_key("C"), Some(Key::default()));
    assert_eq!(parse_key(&key_label(Key { tonic: 1, minor: false })), Some(Key { tonic: 1, minor: false }));
    assert_eq!(parse_key("C7"), None);
}

#[test]
fn an_edit_belongs_to_the_unit_holding_its_time_and_clears() {
    let mut h = Harmony::default();
    h.set_chord_edit((1.0, 2.0), Some(chord(0, Quality::Maj)));
    h.set_chord_edit((2.0, 3.0), Some(None));
    // A re-analysis that moved the beats a little still finds them.
    assert_eq!(h.chord_edit((1.1, 2.1)), Some(chord(0, Quality::Maj)));
    assert_eq!(h.chord_edit((2.1, 3.1)), Some(None));
    h.set_chord_edit((1.1, 2.1), None);
    assert_eq!(h.chord_edit((1.0, 2.0)), None);
    assert_eq!(h.chord_edits.len(), 1);
}

#[test]
fn a_point_replaces_the_one_it_was_dragged_from() {
    let mut h = Harmony::default();
    h.pin(4.0, None, 0.05);
    h.pin(2.0, None, 0.05);
    h.pin(4.5, Some(4.0), 0.05);
    assert_eq!(h.pins, [2.0, 4.5]);
}
