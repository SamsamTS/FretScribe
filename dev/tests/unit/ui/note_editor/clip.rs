use super::super::testkit::*;
use super::*;
use fretscribe_core::{GraceKind, GraceNote, LinkType};

#[test]
fn copy_keeps_relative_timing_and_internal_links_and_paste_gives_fresh_ids() {
    let mut p = project();
    let (a, b, outside) = (add(&mut p, 60, 1.0, 2.0), add(&mut p, 62, 2.5, 3.0), add(&mut p, 64, 3.0, 4.0));
    p.link_notes(a, b, LinkType::Slide).unwrap();
    p.link_notes(b, outside, LinkType::Slide).unwrap();
    let tempo = TempoMap::new(&p.measures);
    let clip = Clipboard::copy(&p, &tempo, &[a, b]).unwrap();
    let (edit, ids) = clip.commit(&mut p, &tempo, at(5.0), "Paste").unwrap();
    assert_eq!(ids.len(), 2);
    assert!(ids.iter().all(|id| ![a, b, outside].contains(id)));
    let (na, nb) = (p.note(ids[0]).unwrap(), p.note(ids[1]).unwrap());
    let beats = |p| tempo.pos_to_beats(p).unwrap();
    assert_eq!((beats(na.start), beats(na.end)), (5.0, 6.5));
    assert_eq!((beats(nb.start), beats(nb.end)), (6.5, 7.0));
    assert_eq!(p.outgoing(ids[0]), Some((ids[1], LinkType::Slide)));
    assert_eq!(p.outgoing(ids[1]), None);
    assert_eq!(p.note(ids[1]).unwrap().technique, None);
    assert_eq!(p.outgoing(b), Some((outside, LinkType::Slide)));
    edit.undo(&mut p);
    assert_eq!(p.notes.len(), 3);
}

#[test]
fn grace_notes_travel_with_their_main_note_and_orphans_stay_behind() {
    let mut p = project();
    let (main, grace, lone) = (add(&mut p, 60, 1.0, 2.0), add(&mut p, 62, 0.9, 1.0), add(&mut p, 64, 3.0, 4.0));
    for id in [grace, lone] {
        let m = if id == grace { main } else { 999 };
        p.notes.iter_mut().find(|n| n.id == id).unwrap().grace_of = Some(GraceNote { main: m, kind: GraceKind::Acciaccatura, on_beat: false });
    }
    let tempo = TempoMap::new(&p.measures);
    let clip = Clipboard::copy(&p, &tempo, &[main, lone]).unwrap();
    let notes = clip.paste_notes(&tempo, at(8.0), 100, (&p.tuning, p.capo));
    assert_eq!(notes.len(), 2);
    let g = notes.iter().find(|n| n.grace_of.is_some()).unwrap();
    assert_eq!(g.grace_of.unwrap().main, 100);
    assert!((tempo.pos_to_beats(g.start).unwrap() - 8.0).abs() < 1e-9);
}

#[test]
fn ghost_shows_the_pasted_links_and_duplicate_lands_after_the_selection() {
    let mut p = project();
    let (a, b) = (add(&mut p, 60, 1.0, 2.0), add(&mut p, 62, 2.0, 3.0));
    p.link_notes(a, b, LinkType::Legato).unwrap();
    let tempo = TempoMap::new(&p.measures);
    let clip = Clipboard::copy(&p, &tempo, &[a, b]).unwrap();
    let ghost = clip.ghost(&tempo, at(4.0), (&p.tuning, p.capo));
    assert_eq!(ghost.glyphs.len(), 2);
    assert_eq!(ghost.glyphs[1].legato_from, Some(0));
    assert_eq!(ghost.glyphs[0].start_sec, sec(4.0));
    assert_eq!(clip.end_pos(&tempo), at(3.0));
}

#[test]
fn copying_nothing_gives_no_clipboard() {
    let p = project();
    assert!(Clipboard::copy(&p, &TempoMap::new(&p.measures), &[]).is_none());
}

#[test]
fn paste_drops_automatic_strings_but_keeps_locked_ones() {
    let mut p = project();
    let (a, b) = (add(&mut p, 60, 1.0, 2.0), add(&mut p, 62, 2.0, 3.0));
    let fret = 62 - p.tuning.open_strings[2];
    for (id, lock) in [(a, false), (b, true)] {
        let n = p.notes.iter_mut().find(|n| n.id == id).unwrap();
        (n.string_fret, n.locked_fret) = (Some((2, fret)), lock);
    }
    let tempo = TempoMap::new(&p.measures);
    let notes = Clipboard::copy(&p, &tempo, &[a, b]).unwrap().paste_notes(&tempo, at(5.0), 100, (&p.tuning, p.capo));
    assert_eq!((notes[0].string_fret, notes[1].string_fret), (None, Some((2, fret))));
}

fn clip_of(p: &Project, ids: &[u64]) -> Clipboard {
    Clipboard::copy(p, &TempoMap::new(&p.measures), ids).unwrap()
}

#[test]
fn clipboard_text_round_trips() {
    let mut p = project();
    let (a, b) = (add(&mut p, 60, 1.0, 2.0), add(&mut p, 62, 2.0, 3.0));
    p.link_notes(a, b, LinkType::Slide).unwrap();
    let clip = clip_of(&p, &[a, b]);
    let text = clip.to_text();
    assert!(text.contains("fretscribe-notes"));
    assert_eq!(Clipboard::from_text(&text), Some(clip));
}

#[test]
fn text_that_is_not_ours_or_holds_anything_unrecognised_is_rejected_whole() {
    let mut p = project();
    let a = add(&mut p, 60, 1.0, 2.0);
    let text = clip_of(&p, &[a]).to_text();
    let edit = |from: &str, to: &str| text.replacen(from, to, 1);
    assert!(Clipboard::from_text(&text).is_some());
    for bad in [
        String::new(),
        "just some text".into(),
        "[1,2]".into(),
        edit("\"version\":1", "\"version\":2"),
        edit("fretscribe-notes", "other"),
        edit("\"midi\":60", "\"midi\":200"),
        edit("\"note\":{", "\"note\":{\"technique\":\"from_the_future\","),
        edit("\"notes\":[", "\"notes\":[]").replace("]]", "]"),
    ] {
        assert!(Clipboard::from_text(&bad).is_none(), "{bad}");
    }
    let mut twice = clip_of(&p, &[a]);
    twice.notes.push(twice.notes[0].clone());
    assert!(Clipboard::from_text(&twice.to_text()).is_none(), "duplicate ids");
    twice.notes.clear();
    assert!(Clipboard::from_text(&twice.to_text()).is_none(), "no notes");
}

#[test]
fn a_locked_fret_survives_only_where_it_gives_the_same_pitch() {
    let mut p = project();
    let a = add(&mut p, 64, 1.0, 2.0);
    let n = p.notes.iter_mut().find(|n| n.id == a).unwrap();
    // Open strings of the test tuning: string 0 is the lowest.
    let (string, fret) = (0u8, 64 - p.tuning.open_strings[0]);
    (n.string_fret, n.locked_fret) = (Some((string, fret)), true);
    let tempo = TempoMap::new(&p.measures);
    let clip = clip_of(&p, &[a]);
    let paste = |tuning: &Tuning, capo| clip.paste_notes(&tempo, at(5.0), 100, (tuning, capo));
    assert_eq!(paste(&p.tuning, 0)[0].string_fret, Some((string, fret)));
    let drop_d = Tuning { name: "Drop".into(), open_strings: p.tuning.open_strings.iter().map(|m| m - 2).collect() };
    let n = &paste(&drop_d, 0)[0];
    assert_eq!((n.string_fret, n.locked_fret), (None, false));
    assert_eq!(paste(&p.tuning, fret + 1)[0].string_fret, None, "behind the capo");
}

#[test]
fn a_stroke_is_copied_whole_and_pasted_as_a_stroke_even_from_a_single_selected_note() {
    let mut p = project();
    let ids = [add(&mut p, 40, 1.0, 2.0), add(&mut p, 45, 1.0, 2.0), add(&mut p, 50, 1.0, 2.0)];
    p.stroke_selection(&ids, None).unwrap();
    let tempo = TempoMap::new(&p.measures);
    let clip = Clipboard::copy(&p, &tempo, &ids[..1]).unwrap();
    let notes = clip.paste_notes(&tempo, at(8.0), 100, (&p.tuning, p.capo));
    assert_eq!(notes.len(), 3);
    assert_eq!(notes.iter().filter(|n| n.stroke().is_some_and(|g| g.main == 102)).count(), 2);
}
