use super::*;
use crate::model::{GraceKind, GraceNote, Legato, LegatoLink, TimeSignature};
use crate::{NotePolicy, Propagation};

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

/// What each measure plays: its pitches, `*` on a copy, `-` when silent.
fn shape(p: &Project) -> String {
    let e = expand(p).project;
    let map = TempoMap::new(&e.measures);
    let heard = |i: usize| {
        let midis: Vec<String> = e.notes.iter().filter(|n| map.index_of(n.start.measure) == Some(i)).map(|n| n.midi.to_string()).collect();
        let text = if midis.is_empty() { "-".to_owned() } else { midis.join("+") };
        if p.measures[i].repeat_of.is_some() {
            text + "*"
        } else {
            text
        }
    };
    (0..p.measures.len()).map(heard).collect::<Vec<_>>().join(" ")
}

/// Notes 60, 61, 62 in the first three measures.
fn three() -> Project {
    let mut p = grid();
    for i in 0..3 {
        note(&mut p, i, 0.0, 60 + i as u8);
    }
    p
}

/// The three measures of `three`, copied after themselves.
fn copied(times: usize) -> Project {
    let mut p = three();
    p.copy_measures(3, &[0, 1, 2], times, None, None).unwrap();
    p.validate().unwrap();
    p
}

#[test]
fn copies_follow_the_list_and_show_their_source_numbers() {
    let p = copied(2);
    assert_eq!(shape(&p), "60 61 62 60* 61* 62* 60* 61* 62* - - -");
    assert_eq!(display_numbers(&p.measures, 0), [1, 2, 3, 1, 2, 3, 1, 2, 3, 4, 5, 6]);
    assert_eq!(parse_measures(&p.measures, 0, "1-2, 4"), Some(vec![0, 1, 9]));
    for bad in ["", "0", "3-1", "7", "a"] {
        assert_eq!(parse_measures(&p.measures, 0, bad), None, "{bad}");
    }
    assert_eq!(number_list(&[1, 2, 1, 2, 3, 7]), "1-2, 1-3, 7");
    // Past the end of the grid, the rest is left out.
    let mut p = three();
    p.copy_measures(9, &[0, 1], 3, None, None).unwrap();
    assert_eq!(shape(&p), "60 61 62 - - - - - - 60* 61* 60*");
}

#[test]
fn what_is_in_the_way_asks_to_move_or_be_overwritten() {
    let mut p = three();
    let before = p.clone();
    let clash = |notes, can_move| Err(EditError::RepeatConflict { notes, can_move });
    assert_eq!(p.copy_measures(1, &[0], 1, None, None), clash(1, true));
    assert_eq!(p, before);
    p.copy_measures(1, &[0], 1, Some(RepeatOverlap::Move), None).unwrap();
    assert_eq!(shape(&p), "60 60* 61 62 - - - - - - - -");
    let mut p = before.clone();
    p.copy_measures(1, &[0], 1, Some(RepeatOverlap::Overwrite), None).unwrap();
    assert_eq!(shape(&p), "60 60* 62 - - - - - - - - -");
    p.validate().unwrap();
    let mut p = before.clone();
    for i in 3..12 {
        note(&mut p, i, 0.0, 70);
    }
    assert_eq!(p.copy_measures(1, &[0], 1, Some(RepeatOverlap::Move), None), clash(1, false));
    let mut p = before;
    assert_eq!(p.copy_measures(2, &[0, 2], 1, None, None), Err(EditError::CopyOntoSource));
    p.copy_measures(3, &[0], 1, None, None).unwrap();
    assert_eq!(p.copy_measures(4, &[3], 1, None, None), Err(EditError::InvalidCopy), "a copy is not a source");
}

#[test]
fn the_source_is_always_the_leftmost() {
    let mut p = grid();
    note(&mut p, 5, 0.0, 60);
    p.copy_measures(1, &[5], 1, None, None).unwrap();
    assert_eq!(shape(&p), "- 60 - - - 60* - - - - - -");
    p.validate().unwrap();
    // Overwriting a source leaves its notes to the copies.
    let mut p = three();
    p.copy_measures(3, &[0], 1, None, None).unwrap();
    p.copy_measures(0, &[1], 1, Some(RepeatOverlap::Overwrite), None).unwrap();
    assert_eq!(shape(&p), "61 61* 62 60 - - - - - - - -");
    p.validate().unwrap();
}

#[test]
fn another_signature_keeps_the_barlines_or_the_tempo() {
    let mut p = three();
    p.set_time_sig_scoped(5, TimeSignature::new(3, 4), Propagation::identical_if(false), NotePolicy::FollowGrid).unwrap();
    let starts = |p: &Project| p.measures.iter().map(|m| m.start_sec).collect::<Vec<_>>();
    assert_eq!(p.copy_measures(5, &[0], 1, None, None), Err(EditError::SignatureMismatch));
    let mut kept = p.clone();
    kept.copy_measures(5, &[0], 1, None, Some(SigFix::KeepBarlines)).unwrap();
    assert_eq!(starts(&kept), starts(&p));
    assert!((kept.measures[5].tempo_bpm - p.measures[5].tempo_bpm * 4.0 / 3.0).abs() < 1e-9);
    let mut moved = p.clone();
    moved.copy_measures(5, &[0], 1, None, Some(SigFix::KeepTempo)).unwrap();
    assert!((moved.measures[6].start_sec - p.measures[6].start_sec - 0.5).abs() < 1e-9);
    assert_eq!(moved.measures[5].time_sig, TimeSignature::COMMON);
}

#[test]
fn copies_are_expanded_or_cleared_over_a_span() {
    let mut p = copied(2);
    p.expand_copies(4, 2).unwrap();
    assert_eq!(shape(&p), "60 61 62 60* 61 62 60* 61* 62* - - -");
    p.clear_measures(6, 2, None).unwrap();
    assert_eq!(shape(&p), "60 61 62 60* 61 62 - - 62* - - -");
    p.validate().unwrap();
}

#[test]
fn losing_a_source_asks_what_its_copies_become() {
    let p = copied(1);
    let mut kept = p.clone();
    assert_eq!(kept.delete_measure(1, NotePolicy::FollowGrid, false), Err(EditError::HasCopies { copies: 1 }));
    kept.delete_source_measure(1, NotePolicy::FollowGrid, true, Some(SourceCopies::Expand)).unwrap();
    assert_eq!(shape(&kept), "60 62 60* 61 62* - - - - - -");
    let mut emptied = p.clone();
    emptied.clear_measures(1, 1, Some(SourceCopies::Clear)).unwrap();
    assert_eq!(shape(&emptied), "60 - 62 60* - 62* - - - - - -");
    let mut p = p;
    assert_eq!(p.split_measure(0, 2.0), Err(EditError::CopyMeasure));
    assert_eq!(p.merge_measures(2), Err(EditError::CopyMeasure));
}

#[test]
fn let_ring_is_the_source_s() {
    let mut p = copied(1);
    p.set_let_ring(3, true, false).unwrap();
    assert!(p.measures[0].let_ring && p.measures[3].let_ring);
}

#[test]
fn expansion_copies_links_graces_and_clips_at_barlines() {
    let mut p = copied(1);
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
    // Nothing runs on into a copy, nor from the copy of measure 3 into what follows it.
    assert_eq!(len(e.project.note(crossing).unwrap()), 48);
    assert_eq!(len(&copied(crossing)), 48);
}

#[test]
fn to_source_and_json_round_trip() {
    let p = copied(1);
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
    let p = copied(1);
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
fn copies_perform_like_the_same_music_written_out() {
    let mut plain = grid();
    for i in 0..9 {
        note(&mut plain, i, 0.0, 60 + (i % 3) as u8);
    }
    assert_eq!(heard(&expand(&copied(2)).project), heard(&plain));
}
