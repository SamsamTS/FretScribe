use super::*;
use crate::model::{GraceKind, GraceNote, Legato, LegatoLink};

fn grid() -> Project {
    crate::testkit::project(24.0)
}

/// A note of one beat at `beat` of measure `index`.
fn note(p: &mut Project, index: usize, beat: f64, midi: u8) -> u64 {
    let id = crate::tracks::next_note_id(p);
    let m = p.measures[index].id;
    p.notes.push(Note::new(id, midi, TimePos::at(m, beat), TimePos::at(m, beat + 1.0)));
    id
}

/// Each measure as `source id`, `.pass` when in a section.
fn shape(p: &Project) -> String {
    p.measures
        .iter()
        .take(p.measures.iter().rposition(|m| m.repeat_pass > 0).map_or(0, |i| i + 1))
        .map(|m| match m.repeat_pass {
            0 => m.id.to_string(),
            pass => format!("{}.{pass}", m.repeat_of.unwrap_or(m.id)),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Measures 1..=3 (indices 0..3) repeated `plays` times, one note in each.
fn repeated(plays: u8) -> Project {
    let mut p = grid();
    for i in 0..3 {
        note(&mut p, i, 0.0, 60 + i as u8);
    }
    p.set_repeat_start(0, true).unwrap();
    p.set_repeat_end(2, Some(plays), None).unwrap();
    p.validate().unwrap();
    p
}

fn only(p: &Project) -> Section {
    let all = sections(&p.measures);
    assert_eq!(all.len(), 1, "{}", shape(p));
    all[0]
}

fn sets(p: &Project) -> Vec<String> {
    let s = only(p);
    let all = passes(&p.measures);
    members(&p.measures, &s).into_iter().map(|i| format!("{}:{}", p.measures[i].id, pass_label(&all[i]))).collect()
}

fn midis_by_measure(p: &Project) -> Vec<u8> {
    let e = expand(p);
    let map = TempoMap::new(&e.project.measures);
    let mut notes: Vec<_> = e.project.notes.iter().map(|n| (map.pos_to_ticks(n.start), n.midi)).collect();
    notes.sort_unstable();
    notes.into_iter().map(|n| n.1).collect()
}

#[test]
fn closing_fills_copies_without_changing_the_grid() {
    for plays in [2, 3, 5] {
        let p = repeated(plays);
        assert_eq!(p.measures.len(), 12);
        let s = only(&p);
        assert_eq!((s.start, s.plays, s.end), (0, plays, (3 * usize::from(plays)).min(12) - 1));
        assert!(sets(&p)[0].starts_with("1:1"));
    }
    let p = repeated(2);
    assert_eq!(shape(&p), "1.1 2.1 3.1 1.2 2.2 3.2");
    assert_eq!(midis_by_measure(&p), [60, 61, 62, 60, 61, 62]);
    assert_eq!((p.display_number(4), p.display_number(6)), (2, 4));
}

#[test]
fn markers_are_validated_and_removal_empties_the_copies() {
    let mut p = grid();
    assert_eq!(p.set_repeat_end(1, Some(2), None), Err(EditError::InvalidRepeat));
    p.set_repeat_start(1, true).unwrap();
    assert_eq!(open_start(&p.measures), Some(1));
    assert_eq!(p.set_repeat_start(3, true), Err(EditError::InvalidRepeat));
    p.set_repeat_start(1, false).unwrap();
    assert_eq!(open_start(&p.measures), None);
    let mut p = repeated(3);
    p.set_repeat_start(0, false).unwrap();
    assert!(sections(&p.measures).is_empty());
    assert!(p.measures.iter().all(|m| m.repeat_of.is_none() && !m.repeat_start && m.repeat_end.is_none()));
    assert_eq!(p.notes.len(), 3);
}

#[test]
fn set_pass_inserts_removes_and_promotes() {
    let mut p = repeated(2);
    p.set_pass(1, 1, false, None).unwrap();
    assert_eq!(shape(&p), "1.1 3.1 1.2 5.2 3.2");
    assert_eq!(p.measures.len(), 12);
    assert_eq!(sets(&p), ["1:1-2", "5:2", "3:1-2"]);
    assert_eq!(midis_by_measure(&p), [60, 62, 60, 61, 62]);
    // Numbers follow the written score: the second ending comes before the common last measure.
    assert_eq!([0, 1, 2, 3, 4].map(|i| p.display_number(i)), [1, 3, 1, 2, 3]);
    p.validate().unwrap();
    assert_eq!(p.set_pass(3, 2, false, None), Err(EditError::InvalidRepeat), "last pass of a measure");
    p.set_pass(3, 1, true, None).unwrap();
    assert_eq!(shape(&p), "1.1 2.1 3.1 1.2 2.2 3.2");
    assert_eq!(midis_by_measure(&p), [60, 61, 62, 60, 61, 62]);
    p.validate().unwrap();
}

#[test]
fn a_measure_on_one_pass_or_on_passes_one_and_three() {
    let mut p = repeated(3);
    p.set_pass(1, 1, false, None).unwrap();
    assert_eq!(shape(&p), "1.1 3.1 1.2 5.2 3.2 1.3 5.3 3.3");
    assert_eq!(sets(&p)[1], "5:2-3");
    let mut p = repeated(3);
    p.set_pass(4, 2, false, None).unwrap();
    assert_eq!(sets(&p)[1], "2:1 3");
    assert_eq!(pass_label(&[1, 2, 3, 5]), "1-3 5");
}

#[test]
fn a_pass_exclusive_measure_stays_in_the_section() {
    // The ambiguous shape without a stored pass: "A C | A B" with B only on pass 2.
    let mut p = repeated(2);
    p.set_pass(1, 1, false, None).unwrap();
    p.set_pass(4, 2, false, None).unwrap();
    assert_eq!(shape(&p), "1.1 3.1 1.2 5.2");
    assert_eq!(sets(&p), ["1:1-2", "5:2", "3:1"]);
}

#[test]
fn endings_are_added_and_removed_with_the_markers_moving() {
    let mut p = repeated(2);
    p.add_ending(2, Side::After, None).unwrap();
    assert_eq!(shape(&p), "1.1 2.1 3.1 7.1 1.2 2.2 3.2");
    assert_eq!(sets(&p).last().unwrap(), "7:1");
    assert_eq!((p.measures[3].repeat_end, p.measures[2].repeat_end), (Some(2), None));
    p.add_ending(0, Side::Before, None).unwrap();
    assert!(p.measures[0].repeat_start && !p.measures[1].repeat_start);
    assert_eq!(sets(&p)[0], "8:1");
    p.add_ending(5, Side::Before, None).unwrap();
    p.validate().unwrap();
    assert_eq!(sets(&p).iter().filter(|s| s.ends_with(":2")).count(), 1);

    p.remove_ending(0, false).unwrap();
    // Next in score order: the pass 2 ending written before measure 1.
    assert_eq!(p.measures.iter().find(|m| m.repeat_start).map(|m| m.id), Some(9));
    let end = p.measures.iter().position(|m| m.id == 7).unwrap();
    p.remove_ending(end, false).unwrap();
    assert_eq!(p.measures.iter().find_map(|m| m.repeat_end.map(|_| m.id)), Some(3));
    assert_eq!(p.remove_ending(1, false), Err(EditError::NeedsConfirmation { notes: 1 }));
    p.remove_ending(1, true).unwrap();
    assert_eq!(p.notes.len(), 2);
    p.validate().unwrap();
}

#[test]
fn counts_keep_customised_passes() {
    let mut p = repeated(2);
    p.set_pass(1, 2, false, None).unwrap();
    p.set_repeat_end(2, Some(3), None).unwrap();
    assert_eq!(shape(&p), "1.1 2.1 3.1 1.2 3.2 1.3 3.3");
    p.add_ending(3, Side::After, None).unwrap();
    p.set_repeat_end(2, Some(2), None).unwrap();
    assert_eq!(shape(&p), "1.1 2.1 3.1 1.2 8.2 3.2");
    assert_eq!(only(&p).plays, 2);
    p.validate().unwrap();
}

#[test]
fn conflicts_offer_move_or_overwrite() {
    let mut p = grid();
    note(&mut p, 0, 0.0, 60);
    let inside = note(&mut p, 1, 1.0, 70);
    p.set_repeat_start(0, true).unwrap();
    let before = p.clone();
    assert_eq!(p.set_repeat_end(0, Some(3), None), Err(EditError::RepeatConflict { notes: 1, can_move: true, can_overwrite: true }));
    assert_eq!(p, before);
    let mut moved = p.clone();
    moved.set_repeat_end(0, Some(3), Some(RepeatOverlap::Move)).unwrap();
    assert_eq!(moved.note(inside).unwrap().start, TimePos::at(moved.measures[3].id, 1.0));
    moved.validate().unwrap();
    p.set_repeat_end(0, Some(3), Some(RepeatOverlap::Overwrite)).unwrap();
    assert!(p.note(inside).is_none());

    // No empty measure left to move into.
    let mut p = grid();
    for i in 1..12 {
        note(&mut p, i, 0.0, 60);
    }
    p.set_repeat_start(0, true).unwrap();
    assert_eq!(p.set_repeat_end(0, Some(2), Some(RepeatOverlap::Move)), Err(EditError::RepeatConflict { notes: 1, can_move: false, can_overwrite: true }));
}

/// `(measure index, midi)` of every note.
fn placed(p: &Project) -> Vec<(usize, u8)> {
    let map = TempoMap::new(&p.measures);
    let mut v: Vec<_> = p.notes.iter().map(|n| (map.index_of(n.start.measure).unwrap(), n.midi)).collect();
    v.sort_unstable();
    v
}

#[test]
fn endings_grow_into_empty_measures_without_pushing_what_follows() {
    let mut p = repeated(2);
    note(&mut p, 8, 0.0, 80);
    let times: Vec<f64> = p.measures.iter().map(|m| m.start_sec).collect();
    let before = p.clone();
    p.add_ending(2, Side::After, None).unwrap();
    assert_eq!(placed(&p), [(0, 60), (1, 61), (2, 62), (8, 80)]);
    p.remove_ending(3, false).unwrap();
    assert_eq!((shape(&p), placed(&p)), (shape(&before), placed(&before)));
    p.set_pass(1, 1, false, None).unwrap();
    assert_eq!(placed(&p), [(0, 60), (1, 62), (3, 61), (8, 80)]);
    assert_eq!(p.measures.iter().map(|m| m.start_sec).collect::<Vec<_>>(), times);
    p.validate().unwrap();
}

#[test]
fn an_ending_with_no_empty_measure_after_the_repeat_asks() {
    let mut p = repeated(2);
    let next = note(&mut p, 6, 0.0, 80);
    let clash = Err(EditError::RepeatConflict { notes: 1, can_move: true, can_overwrite: true });
    assert_eq!(p.add_ending(2, Side::After, None), clash);
    let mut moved = p.clone();
    moved.add_ending(2, Side::After, Some(RepeatOverlap::Move)).unwrap();
    assert_eq!(placed(&moved).last(), Some(&(7, 80)));
    moved.validate().unwrap();
    p.add_ending(2, Side::After, Some(RepeatOverlap::Overwrite)).unwrap();
    assert!(p.note(next).is_none());
    p.validate().unwrap();

    let mut full = repeated(2);
    full.set_repeat_end(2, Some(4), None).unwrap();
    assert_eq!(full.add_ending(2, Side::After, None), Err(EditError::NoRoom));
}

#[test]
fn a_following_repeat_moves_whole_into_the_empty_measures() {
    let mut p = repeated(2);
    p.set_repeat_start(6, true).unwrap();
    p.set_repeat_end(7, Some(2), None).unwrap();
    assert_eq!(p.add_ending(2, Side::After, None), Err(EditError::RepeatConflict { notes: 0, can_move: true, can_overwrite: false }));
    p.add_ending(2, Side::After, Some(RepeatOverlap::Move)).unwrap();
    let starts: Vec<_> = sections(&p.measures).iter().map(|s| (s.start, s.end)).collect();
    assert_eq!(starts, [(0, 6), (7, 10)]);
    p.validate().unwrap();
}

#[test]
fn deleting_a_source_promotes_its_copy_and_split_merge_are_refused() {
    let mut p = repeated(2);
    p.delete_measure(1, crate::NotePolicy::FollowGrid, false).unwrap();
    assert_eq!(shape(&p), "1.1 3.1 1.2 5.2 3.2");
    assert_eq!(p.notes.len(), 3);
    p.validate().unwrap();
    assert_eq!(p.split_measure(0, 2.0), Err(EditError::CopyMeasure));
    assert_eq!(p.merge_measures(2), Err(EditError::CopyMeasure));
    p.insert_measure(1, crate::NotePolicy::FollowGrid).unwrap();
    assert_eq!(p.measures[1].repeat_pass, 1);
    p.validate().unwrap();
}

#[test]
fn expansion_copies_links_graces_and_clips_at_barlines() {
    let mut p = repeated(2);
    let (a, b) = (note(&mut p, 0, 3.0, 64), note(&mut p, 1, 1.0, 66));
    let g = note(&mut p, 1, 0.5, 65);
    let crossing = note(&mut p, 2, 3.0, 67);
    let next = p.measures[3].id;
    let n = p.note_mut(crossing).unwrap();
    n.end = TimePos::at(next, 1.0);
    let n = p.note_mut(a).unwrap();
    (n.technique, n.link_to) = (Some(Technique::Slide), Some(b));
    p.note_mut(b).unwrap().legato = Some(LegatoLink { kind: Legato::HammerOn, from: a });
    p.note_mut(g).unwrap().grace_of = Some(GraceNote { main: b, kind: GraceKind::Acciaccatura, on_beat: false });
    p.notes.sort_by_key(|n| n.id);
    let e = expand(&p);
    assert_eq!(e.project.notes.len(), 2 * p.notes.len());
    let copy = |id: u64| *e.origin.iter().find(|(_, &o)| o == id).unwrap().0;
    let copied = |id: u64| e.project.note(copy(id)).unwrap().clone();
    assert_eq!(copied(a).link_to, Some(copy(b)));
    assert_eq!(copied(b).legato.unwrap().from, copy(a));
    assert_eq!(copied(g).grace_of.unwrap().main, copy(b));
    let map = TempoMap::new(&p.measures);
    let len = |n: &Note| map.pos_to_ticks(n.end).unwrap() - map.pos_to_ticks(n.start).unwrap();
    // After the copy of measure 3 comes a plain measure, not what follows 3.
    assert_eq!(len(e.project.note(crossing).unwrap()), 96);
    assert_eq!(len(&copied(crossing)), 48);
}

#[test]
fn to_source_and_json_round_trip() {
    let p = repeated(2);
    let map = TempoMap::new(&p.measures);
    assert_eq!(p.to_source(&map, TimePos::at(p.measures[4].id, 2.0)), TimePos::at(2, 2.0));
    assert_eq!(p.to_source(&map, TimePos::at(p.measures[8].id, 2.0)), TimePos::at(p.measures[8].id, 2.0));
    let text = crate::persist::to_json(&crate::persist::ProjectFile::new(p.clone())).unwrap();
    assert_eq!(crate::persist::from_json(&text).unwrap().project, p);
    let plain = crate::persist::to_json(&crate::persist::ProjectFile::new(grid())).unwrap();
    assert!(!plain.contains("repeat"));
    let mut bad = p;
    let id = bad.measures[3].id;
    bad.notes.push(Note::new(99, 60, TimePos::at(id, 0.0), TimePos::at(id, 1.0)));
    assert!(bad.validate().is_err());
}

#[test]
fn a_gesture_in_a_copy_lands_on_the_source_and_stays_there() {
    let p = repeated(2);
    let map = TempoMap::new(&p.measures);
    // Measures are 2 s; 6..12 s are the copies of 0..6 s.
    assert_eq!(fold(&map, &p.measures, 7.0, 7.0), 1.0);
    assert_eq!(fold(&map, &p.measures, 9.0, 7.0), 3.0, "the next copy follows on");
    assert_eq!(fold(&map, &p.measures, 1.0, 7.0), 0.0, "clamped to the first copy");
    assert_eq!(fold(&map, &p.measures, 13.0, 7.0), 6.0);
    assert_eq!(fold(&map, &p.measures, 8.0, 1.0), 6.0, "from a real measure into a copy");
    assert_eq!(fold(&map, &p.measures, -1.0, 1.0), -1.0);
    assert_eq!(fold(&map, &grid().measures, 30.0, 1.0), 30.0);
}

/// What plays, without the ids.
fn heard(p: &Project) -> Vec<(u8, f64, f64)> {
    let mut v: Vec<_> = crate::perform::performance(p, false).iter().map(|n| (n.midi, n.start_sec, n.end_sec)).collect();
    v.sort_by(|a, b| a.1.total_cmp(&b.1));
    v
}

#[test]
fn a_repeated_section_performs_like_the_same_music_written_out() {
    for plays in [2, 3] {
        let p = repeated(plays);
        let mut plain = grid();
        for i in 0..3 * usize::from(plays) {
            note(&mut plain, i, 0.0, 60 + (i % 3) as u8);
        }
        assert_eq!(heard(&expand(&p).project), heard(&plain));
    }
    // A measure on the second pass only.
    let mut p = repeated(2);
    p.add_ending(2, Side::After, None).unwrap();
    let e = expand(&p).project;
    let mut plain = grid();
    for (i, m) in e.measures.iter().enumerate() {
        let src = m.repeat_of.unwrap_or(m.id);
        if let Some(n) = p.notes.iter().find(|n| n.start.measure == src) {
            note(&mut plain, i, 0.0, n.midi);
        }
    }
    assert_eq!(heard(&e), heard(&plain));
}

#[test]
fn a_close_the_last_pass_skips_moves_to_the_measure_after_the_section() {
    let mut p = repeated(3);
    p.set_pass(2, 3, false, None).unwrap();
    let marks: Vec<_> = compact(&p.measures, 12).iter().map(|w| (w.close, w.ending)).collect();
    assert_eq!(marks[..4], [(0, 0), (0, 0), (0, 0b011), (3, 0b100)]);
}

#[test]
fn passes_no_repeat_can_say_are_written_out_and_the_rest_stay_repeated() {
    let mut p = repeated(3);
    p.set_pass(2, 3, false, None).unwrap();
    // The score ends with the section, then another repeat starts right after it: no measure can take the third ending.
    let end = only(&p).end + 1;
    let mut followed = p.clone();
    followed.set_repeat_start(end, true).unwrap();
    followed.set_repeat_end(end, Some(2), None).unwrap();
    for (p, limit) in [(&p, end), (&followed, 12)] {
        let written = compact(&p.measures, limit);
        assert_eq!(written[..5].iter().map(|w| (w.index, w.close)).collect::<Vec<_>>(), [(0, 0), (1, 0), (2, 2), (6, 0), (7, 0)]);
    }
    assert_eq!(followed.display_number(end), 6);
}
