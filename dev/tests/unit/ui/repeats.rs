use fretscribe_core::{Note, Project, TimePos, TimeSignature, Track, TrackRole};

use super::*;

/// The first measure, copied once.
fn project() -> Project {
    let mut p = Project::new(Track::new(1, "Guitar", TrackRole::Guitar), 12.0, 120.0, TimeSignature::COMMON);
    let m = p.measures[0].id;
    p.notes.push(Note::new(1, 60, TimePos::at(m, 0.0), TimePos::at(m, 1.0)));
    p.copy_measures(1, &[0], 1, None, None).unwrap();
    p
}

#[test]
fn ids_map_both_ways() {
    let e = repeat::expand(&project());
    let shown = with_copies(&[1], &e);
    assert_eq!(shown.len(), 2);
    assert!(shown.iter().all(|&id| source_id(Some(&e), id) == 1));
    assert_eq!(source_id(None, 7), 7);
}
