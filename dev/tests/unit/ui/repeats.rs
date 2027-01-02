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

#[test]
fn a_preview_over_a_boundary_shows_the_tied_pieces() {
    let p = project();
    let map = TempoMap::new(&p.measures);
    let glyph = crate::spectro::GhostGlyph { midi: 60, start_sec: 1.5, end_sec: 2.5, link_to: None, legato_from: None, grace: false, technique: None, vibrato: false };
    let mut ghost = GhostShape { glyphs: vec![glyph] };
    split_ghost(&mut ghost, &p, &map);
    let pieces: Vec<_> = ghost.glyphs.iter().map(|g| (g.start_sec, g.end_sec, g.legato_from)).collect();
    assert_eq!(pieces, [(1.5, 2.0, None), (2.0, 2.5, Some(0))]);
}
