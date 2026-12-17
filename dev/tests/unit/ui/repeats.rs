use fretscribe_core::{Note, Project, TimePos, TimeSignature, Track, TrackRole};

use super::*;

/// Three measures played twice, the second one only the first time.
fn project() -> Project {
    let mut p = Project::new(Track::new(1, "Guitar", TrackRole::Guitar), 12.0, 120.0, TimeSignature::COMMON);
    let m = p.measures[0].id;
    p.notes.push(Note::new(1, 60, TimePos::at(m, 0.0), TimePos::at(m, 1.0)));
    p.set_repeat_start(0, true).unwrap();
    p.set_repeat_end(2, Some(2), None).unwrap();
    p.set_pass(1, 2, false).unwrap();
    p
}

#[test]
fn lanes_follow_the_passes_and_endings() {
    let p = project();
    let s = repeat::sections(&p.measures)[0];
    assert_eq!(runs(&s, |i| p.measures[i].repeat_pass), [(0, 2, 1), (3, 4, 2)]);
    assert_eq!(endings(&p.measures, &s), [(1, 1, "1".to_owned())]);
}

#[test]
fn ids_map_both_ways() {
    let e = repeat::expand(&project());
    let shown = with_copies(&[1], &e);
    assert_eq!(shown.len(), 2);
    assert!(shown.iter().all(|&id| source_id(Some(&e), id) == 1));
    assert_eq!(source_id(None, 7), 7);
}
