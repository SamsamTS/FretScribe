use super::*;
use crate::testkit::add;
use crate::{LinkType, Note, TempoMap};

fn chord(p: &mut Project, midis: &[u8], start: f64, end: f64) -> Vec<u64> {
    midis.iter().map(|&m| add(p, m, start, end)).collect()
}

fn ticks(p: &Project, id: u64) -> (i64, i64) {
    let map = TempoMap::new(&p.measures);
    let n = p.note(id).unwrap();
    (map.pos_to_ticks(n.start).unwrap(), map.pos_to_ticks(n.end).unwrap())
}

fn starts(p: &Project, ids: &[u64]) -> Vec<i64> {
    ids.iter().map(|&i| ticks(p, i).0).collect()
}

#[test]
fn down_on_beat_times_for_2_3_6_notes() {
    for (midis, want) in [(vec![40u8, 45], vec![0, 12]), (vec![40, 45, 50], vec![0, 6, 12]), (vec![40, 45, 50, 55, 59, 64], vec![0, 2, 4, 7, 9, 12])] {
        let mut p = crate::testkit::project(8.0);
        let ids = chord(&mut p, &midis, 1.0, 2.0);
        let b = ticks(&p, ids[0]).0;
        p.stroke_selection(&ids, None).unwrap();
        let got: Vec<i64> = starts(&p, &ids).iter().map(|s| s - b).collect();
        assert_eq!(got, want);
        assert_eq!(p.chord_onset(ids[0]), p.note(ids[0]).map(|n| n.start));
        assert_eq!(p.note(ids[0]).unwrap().stroke().unwrap().kind, GraceKind::StrokeDown);
        assert!(p.note(*ids.last().unwrap()).unwrap().grace_of.is_none());
        assert!(ids.iter().all(|&i| ticks(&p, i).1 == b + 48));
    }
}

#[test]
fn up_before_beat_and_direction_toggle() {
    let mut p = crate::testkit::project(8.0);
    let ids = chord(&mut p, &[40, 45, 50], 1.0, 2.0);
    let b = ticks(&p, ids[0]).0;
    p.stroke_selection(&ids, Some(GraceKind::StrokeUp)).unwrap();
    assert_eq!(starts(&p, &ids), vec![b + 12, b + 6, b]);
    assert_eq!(p.stroke_group(ids[1]).unwrap().last(), Some(&ids[0]));
    p.flip_stroke_timing(ids[0]).unwrap();
    assert_eq!(starts(&p, &ids), vec![b, b - 6, b - 12]);
    assert_eq!(p.chord_onset(ids[2]), p.note(ids[0]).map(|n| n.start));
    p.stroke_selection(&[ids[1]], None).unwrap();
    assert_eq!(starts(&p, &ids), vec![b - 12, b - 6, b]);
    let g = p.note(ids[0]).unwrap().stroke().unwrap();
    assert_eq!((g.kind, g.on_beat, g.main), (GraceKind::StrokeDown, false, ids[2]));
}

#[test]
fn flip_round_trip_and_onset_invariant() {
    let mut p = crate::testkit::project(8.0);
    let ids = chord(&mut p, &[40, 45, 50], 1.0, 2.0);
    let before = p.clone();
    p.stroke_selection(&ids, None).unwrap();
    let onset = p.chord_onset(ids[0]);
    assert_eq!(p.flip_stroke_timing(ids[0]), Ok(false));
    assert_eq!(p.chord_onset(ids[0]), onset);
    assert_eq!(p.flip_stroke_timing(ids[0]), Ok(true));
    assert_eq!(p.chord_onset(ids[0]), onset);
    p.unstroke(ids[1]).unwrap();
    assert_eq!(p.notes, before.notes);
}

#[test]
fn duration_default_and_cap() {
    let mut p = crate::testkit::project(8.0);
    let ids = chord(&mut p, &[40, 45], 1.0, 1.0 + 0.5 * 8.0 / 48.0 * 1.0);
    let b = ticks(&p, ids[0]).0;
    let len = ticks(&p, ids[0]).1 - b;
    p.stroke_selection(&ids, None).unwrap();
    assert_eq!(ticks(&p, ids[1]).0 - b, STROKE_TICKS.min(len - MIN_STROKE_NOTE_TICKS));
    assert_eq!(ticks(&p, ids[1]).1, b + len);
}

#[test]
fn rejections() {
    let mut p = crate::testkit::project(8.0);
    let ids = chord(&mut p, &[40, 45, 50], 1.0, 2.0);
    assert_eq!(p.stroke_selection(&ids[..1], None), Err(StrokeError::TooFew));
    let late = add(&mut p, 55, 1.5, 2.0);
    assert_eq!(p.stroke_selection(&[ids[0], late], None), Err(StrokeError::NotAligned));
    let same = add(&mut p, 40, 1.0, 2.0);
    assert_eq!(p.stroke_selection(&[ids[0], same], None), Err(StrokeError::SamePitch));
    p.notes.iter_mut().find(|n| n.id == ids[1]).unwrap().technique = Some(Technique::Harmonic);
    assert_eq!(p.stroke_selection(&ids, None), Err(StrokeError::Technique(ids[1])));
    p.notes.iter_mut().find(|n| n.id == ids[1]).unwrap().technique = Some(Technique::Dead);
    assert!(p.clone().stroke_selection(&ids, None).is_ok(), "dead notes can be brushed");
    p.notes.iter_mut().find(|n| n.id == ids[1]).unwrap().technique = None;
    let next = add(&mut p, 45, 2.0, 3.0);
    p.link_notes(ids[1], next, LinkType::Tied).unwrap();
    assert!(p.clone().stroke_selection(&ids, None).is_ok(), "linked notes can be brushed");
    let g = p.add_grace_note(ids[2], None, GraceKind::Acciaccatura).unwrap();
    assert_eq!(p.stroke_selection(&[ids[0], g], None), Err(StrokeError::Grace(g)));
}

#[test]
fn strokes_take_links_per_note_and_no_grace_ops() {
    let mut p = crate::testkit::project(8.0);
    let ids = chord(&mut p, &[40, 45, 50], 1.0, 2.0);
    p.stroke_selection(&ids, None).unwrap();
    let after = add(&mut p, 45, 2.0, 3.0);
    assert_eq!((p.can_link(ids[0], after, LinkType::Legato), p.can_link(ids[2], after, LinkType::Legato)), (Ok(()), Ok(())));
    // A stroked chord as the destination: the order of the notes is the chord's, not the strum's.
    let before = add(&mut p, 45, 0.0, 1.0);
    assert!(p.can_link(before, ids[0], LinkType::Slide).is_ok());
    p.link_notes(before, ids[0], LinkType::Slide).unwrap();
    p.link_notes(ids[2], after, LinkType::ShiftSlide).unwrap();
    assert!(ids.iter().all(|&i| p.stroke_group(i).is_some()), "linking keeps the stroke");
    assert!(p.unstroke(ids[0]).is_ok());
    assert!(p.outgoing(before).is_some() && p.outgoing(ids[2]).is_some(), "unstroking keeps the links");
    assert_eq!(p.grace_to_note(ids[0]), Err(crate::GraceError::NotGrace(ids[0])));
    assert_eq!(p.flip_grace_timing(ids[0]), Err(crate::GraceError::NotGrace(ids[0])));
}

#[test]
fn delete_promotes_and_dissolves_without_cascade() {
    let mut p = crate::testkit::project(8.0);
    let ids = chord(&mut p, &[40, 45, 50, 55], 1.0, 2.0);
    p.stroke_selection(&ids, None).unwrap();
    p.remove_note_set(&[ids[3]].into());
    assert_eq!(p.notes.len(), 3);
    assert!(p.notes.iter().find(|n| n.id == ids[2]).unwrap().grace_of.is_none());
    assert_eq!(p.note(ids[0]).unwrap().stroke().unwrap().main, ids[2]);
    p.remove_note_set(&[ids[1]].into());
    p.remove_note_set(&[ids[2]].into());
    assert!(p.note(ids[0]).unwrap().grace_of.is_none());
    p.remove_note_set(&[ids[0]].into());
    assert!(p.notes.is_empty());
}

#[test]
fn json_round_trip() {
    let mut p = crate::testkit::project(8.0);
    let ids = chord(&mut p, &[40, 45, 50], 1.0, 2.0);
    p.stroke_selection(&ids, Some(GraceKind::StrokeUp)).unwrap();
    let back = crate::from_json(&crate::to_json(&crate::ProjectFile::new(p.clone())).unwrap()).unwrap();
    assert_eq!(back.project.notes, p.notes);
    let _: Note = p.notes[0].clone();
}

#[test]
fn an_unknown_stroke_kind_degrades_by_dropping_the_note() {
    let mut p = crate::testkit::project(8.0);
    let ids = chord(&mut p, &[40, 45], 1.0, 2.0);
    p.stroke_selection(&ids, None).unwrap();
    let json = crate::to_json(&crate::ProjectFile::new(p)).unwrap().replace("StrokeDown", "StrokeSideways");
    let back = crate::from_json(&json).unwrap();
    assert_eq!(back.project.notes.len(), 1);
    assert!(back.lossy);
}

#[test]
fn performance_treats_stroke_notes_as_ordinary_notes_at_their_stored_times() {
    let mut p = crate::testkit::project(8.0);
    let ids = chord(&mut p, &[40, 45, 50], 1.0, 2.0);
    let plain = crate::perform::performance(&p, false);
    p.stroke_selection(&ids, None).unwrap();
    let played = crate::perform::performance(&p, false);
    for (&id, want) in ids.iter().zip([0.0, 0.5 * 0.25 / 2.0, 0.5 * 0.25]) {
        let n = played.iter().find(|n| n.id == id).unwrap();
        let before = plain.iter().find(|n| n.id == id).unwrap();
        assert!((n.start_sec - before.start_sec - want).abs() < 1e-6);
        assert!((n.end_sec - before.end_sec).abs() < 1e-6, "ends stay");
        assert_eq!(n.velocity, before.velocity);
    }
    let rings = crate::ring::ring_end_secs(&p);
    assert!(ids.iter().all(|i| rings.contains_key(i)) || rings.is_empty());
}

#[test]
fn the_notation_sees_one_chord_with_a_common_start_and_end() {
    let mut p = crate::testkit::project(8.0);
    let ids = chord(&mut p, &[40, 45, 50], 1.0, 2.0);
    p.stroke_selection(&ids, None).unwrap();
    p.notes.iter_mut().find(|n| n.id == ids[0]).unwrap().end = p.note(ids[1]).unwrap().end;
    let main_end = p.note(ids[2]).unwrap().end;
    let c = crate::collapse_strokes(&p.notes, &p.measures);
    let onset = p.chord_onset(ids[0]);
    assert!(c.iter().all(|n| Some(n.start) == onset && n.end == main_end && n.grace_of.is_none()));
}

#[test]
fn conversion_equalises_ends_and_takes_the_shortest_note_as_the_duration() {
    let mut p = crate::testkit::project(8.0);
    let ids = [add(&mut p, 40, 1.0, 1.125), add(&mut p, 45, 1.0, 2.0), add(&mut p, 50, 1.0, 1.5)];
    let b = ticks(&p, ids[0]).0;
    p.stroke_selection(&ids, None).unwrap();
    assert!(ids.iter().all(|&i| ticks(&p, i).1 == b + 48));
    assert_eq!(ticks(&p, ids[2]).0 - b, 6, "the shortest note was 6 ticks");
}

#[test]
fn resizing_a_stroke_by_the_end_changes_its_duration_or_the_common_end() {
    let mut p = crate::testkit::project(8.0);
    let ids = chord(&mut p, &[40, 45, 50], 1.0, 2.0);
    let b = ticks(&p, ids[0]).0;
    let map = TempoMap::new(&p.measures);
    p.stroke_selection(&ids, None).unwrap();
    p.resize_stroke(ids[0], map.ticks_to_pos(b + 8)).unwrap();
    assert_eq!(starts(&p, &ids), vec![b, b + 4, b + 8]);
    p.resize_stroke(ids[2], map.ticks_to_pos(b + 60)).unwrap();
    assert!(ids.iter().all(|&i| ticks(&p, i).1 == b + 60));
    assert_eq!(starts(&p, &ids), vec![b, b + 4, b + 8]);
}

#[test]
fn the_strum_order_decides_which_note_sits_on_which_string() {
    let mut p = crate::testkit::project(8.0);
    let ids = chord(&mut p, &[55, 60, 64], 1.0, 2.0);
    // Crossed: the lowest note on the highest of the three strings.
    for (&i, sf) in ids.iter().zip([(3u8, 0u8), (1, 15), (2, 14)]) {
        p.notes.iter_mut().find(|n| n.id == i).unwrap().string_fret = Some(sf);
    }
    p.stroke_selection(&ids, None).unwrap();
    let placed: Vec<_> = ids.iter().map(|&i| p.note(i).unwrap().string_fret.unwrap()).collect();
    assert_eq!(placed, vec![(1, 10), (2, 10), (3, 9)]);
}
