use super::*;
use crate::{LinkType, TimePos};

/// Four 4/4 measures used: 0 real, 1 a copy of 0.
fn copied() -> Project {
    let mut p = crate::testkit::project(24.0);
    p.copy_measures(1, &[0], 1, None, None).unwrap();
    p
}

fn at(p: &Project, measure: usize, beat: f64) -> TimePos {
    TimePos::at(p.measures[measure].id, beat)
}

/// Draws `midi` from beat `a` of measure `i` to beat `b` of measure `j` on the expanded project.
fn draw(p: &mut Project, midi: u8, (i, a): (usize, f64), (j, b): (usize, f64), technique: Option<Technique>) -> Result<(), EditError> {
    let shown = expand(p);
    let mut after = shown.flat();
    let id = crate::tracks::next_note_id(&after);
    let mut n = Note::new(id, midi, at(p, i, a), at(p, j, b));
    n.technique = technique;
    after.notes.push(n);
    p.write_back("Draw", &shown, &after).map(|_| p.validate().unwrap())
}

/// Every note heard: measure, beats, pitch, `~` when tied on.
fn heard(p: &Project) -> Vec<String> {
    let e = expand(p).project;
    let map = TempoMap::new(&e.measures);
    let mut out: Vec<(i64, String)> = e
        .notes
        .iter()
        .map(|n| {
            let (a, b) = (map.pos_to_beats(n.start).unwrap(), map.pos_to_beats(n.end).unwrap());
            let tie = if n.technique == Some(Technique::Tie) { "~" } else { "" };
            (map.pos_to_ticks(n.start).unwrap(), format!("{}:{a}-{b}{tie}", n.midi))
        })
        .collect();
    out.sort();
    out.into_iter().map(|x| x.1).collect()
}

#[test]
fn a_note_across_a_copy_boundary_is_split_and_tied() {
    // Into the copy: its tail belongs to the source, so the source plays it too, untied.
    let mut p = copied();
    draw(&mut p, 60, (0, 3.0), (1, 1.0), None).unwrap();
    assert_eq!(p.measures[1].joins, [(60, 60)]);
    assert_eq!(heard(&p), ["60:0-1", "60:3-4~", "60:4-5", "60:7-8"]);
    // Out of the copy, into a real measure.
    let mut p = copied();
    draw(&mut p, 62, (1, 3.0), (2, 1.0), Some(Technique::PalmMute)).unwrap();
    assert_eq!(p.measures[2].joins, [(62, 62)]);
    assert_eq!(heard(&p), ["62:3-4", "62:7-8~", "62:8-9"]);
}

#[test]
fn slides_and_dead_notes_do_not_cross_a_boundary() {
    let mut p = copied();
    let before = p.clone();
    for technique in [Technique::Slide, Technique::Dead] {
        assert_eq!(draw(&mut p, 60, (0, 3.0), (1, 1.0), Some(technique)), Err(EditError::CrossBoundary));
        assert_eq!(p, before);
    }
}

#[test]
fn the_tie_gesture_joins_notes_over_a_boundary_and_unlinking_parts_them() {
    let mut p = copied();
    draw(&mut p, 65, (0, 0.0), (0, 1.0), None).unwrap();
    draw(&mut p, 65, (0, 3.0), (0, 4.0), None).unwrap();
    let link = |p: &mut Project, f: &dyn Fn(&mut Project, u64, u64)| {
        let shown = expand(p);
        let mut after = shown.flat();
        let map = TempoMap::new(&after.measures);
        let find = |beat: f64| after.notes.iter().find(|n| map.pos_to_beats(n.start) == Some(beat)).unwrap().id;
        let (a, b) = (find(3.0), find(4.0));
        f(&mut after, a, b);
        p.write_back("Link", &shown, &after).unwrap();
    };
    link(&mut p, &|p, a, b| p.link_notes(a, b, LinkType::Tied).unwrap());
    assert_eq!((p.measures[1].joins.as_slice(), heard(&p)[1].as_str()), ([(65, 65)].as_slice(), "65:3-4~"));
    link(&mut p, &|p, a, _| assert!(p.unlink(a)));
    assert!(p.measures[1].joins.is_empty());
}

#[test]
fn a_tie_goes_with_its_notes() {
    let mut p = copied();
    draw(&mut p, 60, (1, 3.0), (2, 1.0), None).unwrap();
    let tail = p.notes.iter().find(|n| n.start.measure == p.measures[2].id).unwrap().id;
    p.delete_notes(&[tail]);
    assert!(p.measures[2].joins.is_empty());
}

#[test]
fn a_legato_joins_over_a_boundary() {
    let mut p = copied();
    draw(&mut p, 65, (0, 3.0), (0, 4.0), None).unwrap();
    let shown = expand(&p);
    let mut after = shown.flat();
    let id = crate::tracks::next_note_id(&after);
    after.notes.push(Note::new(id, 67, at(&p, 1, 0.0), at(&p, 1, 1.0)));
    let from = after.notes.iter().find(|n| n.midi == 65).unwrap().id;
    after.link_notes(from, id, LinkType::Legato).unwrap();
    p.write_back("Link", &shown, &after).unwrap();
    assert_eq!(p.measures[1].joins, [(65, 67)]);
    let e = expand(&p).project;
    let hammered: Vec<_> = e.notes.iter().filter(|n| n.legato.is_some()).collect();
    assert_eq!((hammered.len(), hammered[0].start), (1, at(&p, 1, 0.0)));
}
