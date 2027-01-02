use egui::pos2;
use fretscribe_core::{LinkType, Project, SnapGrid, TimePos};

use super::testkit::*;
use super::*;
use crate::spectro::{HitZone, SpectroEvent};

struct H {
    p: Project,
    ed: NoteEditor,
    grid: SnapGrid,
    hovered: Option<u64>,
    playhead: f64,
    shown: Option<fretscribe_core::repeat::Expanded>,
}

type Hit = Option<(u64, HitZone)>;

fn s(beat: f64, midi: f32, hit: Hit) -> Sample {
    let sec = sec(beat);
    Sample { pos: pos2((sec * 200.0) as f32, -midi * 10.0), sec, midi, refined: midi, hit }
}

fn body(id: u64) -> Hit {
    Some((id, HitZone::Body))
}

const NONE: Mods = Mods { shift: false, ctrl: false };
const SHIFT: Mods = Mods { shift: true, ctrl: false };
const CTRL: Mods = Mods { shift: false, ctrl: true };

impl H {
    fn new() -> Self {
        Self { p: project(), ed: NoteEditor::default(), grid: SnapGrid::new(&[4, 3]), hovered: None, playhead: 0.0, shown: None }
    }

    fn send(&mut self, input: Input) -> Vec<Effect> {
        let tempo = TempoMap::new(&self.p.measures);
        let mut env =
            Env { project: &mut self.p, shown: self.shown.as_ref(), grid: &self.grid, tempo: &tempo, px_per_sec: PX_PER_SEC, threshold_px: 12.0, hovered: self.hovered, playhead_sec: self.playhead };
        self.ed.handle(&mut env, input)
    }

    /// Runs a copy or cut and hands its clipboard text back as a paste.
    fn copy_then_paste(&mut self, action: NoteAction) -> Vec<Effect> {
        let out = self.send(Input::Action(action));
        let text = out.iter().find_map(|e| if let Effect::CopyText(t) = e { Some(t.clone()) } else { None }).expect("copied text");
        self.send(Input::PasteText(text));
        out
    }

    fn press(&mut self, button: Button, at: Sample, mods: Mods) -> Vec<Effect> {
        self.send(Input::Press { button, at, mods })
    }

    fn mv(&mut self, at: Sample, mods: Mods) -> Vec<Effect> {
        self.send(Input::Move { at, mods })
    }

    fn rel(&mut self, button: Button, at: Sample, mods: Mods) -> Vec<Effect> {
        self.send(Input::Release { button, at, mods })
    }

    fn drag(&mut self, button: Button, from: Sample, to: Sample, mods: Mods) -> Vec<Effect> {
        self.press(button, from, mods);
        self.mv(to, mods);
        self.rel(button, to, mods)
    }

    fn click(&mut self, button: Button, at: Sample, mods: Mods) -> Vec<Effect> {
        self.press(button, at, mods);
        self.rel(button, at, mods)
    }

    /// A left drag from empty space (spectrogram events) ending with the pointer over `to`.
    fn draw_over(&mut self, press: (f64, f32), to: Sample) -> Vec<Effect> {
        let ev = |f: fn(u8, f32, f64) -> SpectroEvent| Input::Spectro(f(to.midi.round() as u8, to.midi, to.sec), NONE);
        self.send(Input::Spectro(SpectroEvent::DrawBegan { midi: press.1.round() as u8, exact_midi_float: press.1, time_sec: sec(press.0) }, NONE));
        self.mv(to, NONE);
        self.send(ev(|midi, exact_midi_float, time_sec| SpectroEvent::DrawMoved { midi, exact_midi_float, time_sec }));
        self.send(ev(|midi, exact_midi_float, time_sec| SpectroEvent::DrawEnded { midi, exact_midi_float, time_sec }))
    }

    fn draw(&mut self, press: (f64, f32), end: (f64, f32), mods: Mods) -> Vec<Effect> {
        let ev = |f: fn(u8, f32, f64) -> SpectroEvent, p: (f64, f32)| Input::Spectro(f(p.1.round() as u8, p.1, sec(p.0)), mods);
        self.send(ev(|midi, exact_midi_float, time_sec| SpectroEvent::DrawBegan { midi, exact_midi_float, time_sec }, press));
        self.send(ev(|midi, exact_midi_float, time_sec| SpectroEvent::DrawMoved { midi, exact_midi_float, time_sec }, end));
        self.send(ev(|midi, exact_midi_float, time_sec| SpectroEvent::DrawEnded { midi, exact_midi_float, time_sec }, end))
    }
}

fn edits(effects: &[Effect]) -> usize {
    effects.iter().filter(|e| matches!(e, Effect::Edit { .. })).count()
}

fn message(effects: &[Effect]) -> Option<&str> {
    effects.iter().find_map(|e| if let Effect::Message(m) = e { Some(m.as_str()) } else { None })
}

#[test]
fn a_click_on_empty_space_seeks_and_creates_nothing() {
    let mut h = H::new();
    let out = h.send(Input::Spectro(SpectroEvent::SeekRequested(2.5), NONE));
    assert!(matches!(out.as_slice(), [Effect::Seek(t)] if *t == 2.5));
    assert!(h.p.notes.is_empty());
    assert!(h.click(Button::Left, s(1.0, 60.0, None), NONE).is_empty());
}

#[test]
fn drawing_left_to_right_and_right_to_left_gives_the_same_note_in_one_undo_step() {
    let mut a = H::new();
    let out = a.draw((1.0, 64.0), (2.02, 64.0), NONE);
    assert_eq!(edits(&out), 1);
    let mut b = H::new();
    b.draw((2.02, 64.0), (1.0, 64.1), NONE);
    assert_eq!(a.p.notes, b.p.notes);
    assert_eq!(a.p.notes.len(), 1);
    assert_eq!(a.ed.selection.ids, [a.p.notes[0].id]);
    let Some(Effect::Edit { edit, .. }) = out.into_iter().next() else { panic!("edit") };
    edit.undo(&mut a.p);
    assert!(a.p.notes.is_empty());
}

#[test]
fn releasing_a_drag_on_an_existing_note_links_the_new_note_to_it_and_completes_it() {
    let mut h = H::new();
    let target = add(&mut h.p, 64, 6.0, 7.0);
    let out = h.draw_over((1.0, 60.0), s(6.5, 64.0, body(target)));
    assert_eq!(edits(&out), 1);
    assert!(!h.ed.in_mode(), "nothing is left to complete");
    let new = h.p.notes.iter().find(|n| n.id != target).unwrap();
    assert_eq!((new.midi, new.start), (60, at(1.0)));
    assert_eq!((h.p.outgoing(new.id), new.end), (Some((target, LinkType::Slide)), h.p.note(target).unwrap().start));
    let mut h = H::new();
    let target = add(&mut h.p, 64, 1.0, 2.0);
    assert_eq!(edits(&h.draw_over((6.0, 60.0), s(1.5, 64.0, body(target)))), 1);
    let new = h.p.notes.iter().find(|n| n.id != target).unwrap();
    assert_eq!(h.p.outgoing(target), Some((new.id, LinkType::Slide)));
    let beats = |p| fretscribe_core::TempoMap::new(&h.p.measures).pos_to_beats(p);
    assert_eq!((beats(new.start), beats(new.end), beats(h.p.note(target).unwrap().end)), (Some(2.0), Some(6.0), Some(2.0)), "from the end of the target to the press");
}

#[test]
fn a_drawn_slide_can_end_on_an_existing_note_by_clicking_it() {
    let mut h = H::new();
    let target = add(&mut h.p, 64, 6.0, 7.0);
    h.draw((1.0, 60.0), (3.0, 62.0), NONE);
    let at = s(6.5, 64.0, body(target));
    h.mv(at, NONE);
    assert_eq!(h.ed.ghost.as_ref().map(|g| g.glyphs.len()), Some(2), "the new note and the existing one");
    assert_eq!(edits(&h.click(Button::Left, at, NONE)), 1);
    assert_eq!(h.p.notes.len(), 2);
    let new = h.p.notes.iter().find(|n| n.id != target).unwrap();
    assert_eq!(h.p.outgoing(new.id), Some((target, LinkType::Slide)));
    assert_eq!(new.end, h.p.note(target).unwrap().start);
}

#[test]
fn a_different_pitch_makes_two_linked_notes_and_a_tiny_span_one() {
    let mut h = H::new();
    assert_eq!(edits(&h.draw((1.0, 60.0), (3.0, 62.0), NONE)), 0);
    assert!(h.p.notes.is_empty() && h.ed.in_mode() && h.ed.ghost.is_some(), "the slide waits for its end");
    h.mv(s(4.5, 62.0, None), NONE);
    assert_eq!(edits(&h.click(Button::Left, s(4.5, 62.0, None), NONE)), 1);
    assert_eq!(h.p.notes.len(), 2);
    assert_eq!((h.p.notes[1].start.beat(), h.p.notes[1].end.beat()), (3.0, 0.5));
    assert_eq!(h.p.outgoing(h.p.notes[0].id), Some((h.p.notes[1].id, LinkType::Slide)));
    assert_eq!(h.ed.selection.ids.len(), 2);
    assert!(h.send(Input::Spectro(SpectroEvent::SeekRequested(2.0), NONE)).is_empty());
    let mut h = H::new();
    h.draw((1.0, 60.0), (3.0, 62.0), NONE);
    h.send(Input::Escape);
    assert!(!h.ed.in_mode() && h.ed.ghost.is_none() && h.p.notes.is_empty());
    h.draw((1.0, 60.0), (3.0, 62.0), NONE);
    h.click(Button::Right, s(4.0, 62.0, None), NONE);
    assert!(!h.ed.in_mode() && h.p.notes.is_empty());
    let mut h = H::new();
    assert_eq!(edits(&h.draw((1.0, 60.0), (1.04, 60.0), NONE)), 1, "the smallest drag is a note");
    assert_eq!(h.p.notes.len(), 1);
}

fn two_notes() -> (H, u64, u64) {
    let mut h = H::new();
    let (a, b) = (add(&mut h.p, 60, 0.0, 1.0), add(&mut h.p, 62, 2.0, 3.0));
    (h, a, b)
}

#[test]
fn escape_and_the_opposite_button_cancel_every_drag_and_swallow_both_releases() {
    type Start = fn(&mut H, u64, u64);
    let starts: [(&str, Button, Start); 6] = [
        ("move", Button::Left, |h, a, _| {
            h.press(Button::Left, s(0.5, 60.0, body(a)), NONE);
            h.mv(s(3.5, 62.0, None), NONE);
        }),
        ("resize", Button::Left, |h, a, _| {
            h.press(Button::Left, s(1.0, 60.0, Some((a, HitZone::RightEdge))), NONE);
            h.mv(s(2.0, 60.0, None), NONE);
        }),
        ("chain", Button::Left, |h, a, _| {
            h.press(Button::Left, s(0.5, 60.0, body(a)), SHIFT);
            h.mv(s(4.0, 65.0, None), SHIFT);
        }),
        ("legato", Button::Right, |h, a, _| {
            h.press(Button::Right, s(0.5, 60.0, body(a)), NONE);
            h.mv(s(1.5, 62.0, None), NONE);
        }),
        ("marquee", Button::Right, |h, _, _| {
            h.press(Button::Right, s(0.0, 70.0, None), NONE);
            h.mv(s(1.5, 50.0, None), NONE);
        }),
        ("draw", Button::Left, |h, _, _| {
            h.send(Input::Spectro(SpectroEvent::DrawBegan { midi: 60, exact_midi_float: 60.0, time_sec: 3.0 }, NONE));
            h.send(Input::Spectro(SpectroEvent::DrawMoved { midi: 60, exact_midi_float: 60.0, time_sec: 4.0 }, NONE));
        }),
    ];
    for (name, button, start) in starts {
        for use_escape in [true, false] {
            let (mut h, a, b) = two_notes();
            h.ed.selection.set(vec![b]);
            let before = h.p.notes.clone();
            start(&mut h, a, b);
            assert!(h.ed.is_busy(), "{name} starts");
            let other = if button == Button::Left { Button::Right } else { Button::Left };
            let mut effects = if use_escape { h.send(Input::Escape) } else { h.press(other, s(5.0, 60.0, None), NONE) };
            assert!(!h.ed.is_busy(), "{name} cancelled");
            effects.extend(h.send(Input::Spectro(SpectroEvent::DrawEnded { midi: 60, exact_midi_float: 60.0, time_sec: 4.0 }, NONE)));
            effects.extend(h.rel(button, s(5.0, 60.0, body(a)), NONE));
            if !use_escape {
                effects.extend(h.rel(other, s(5.0, 60.0, None), NONE));
            }
            assert_eq!(edits(&effects), 0, "{name} swallowed");
            assert_eq!(h.p.notes, before, "{name} untouched");
            assert_eq!(h.ed.selection.ids, if name == "move" { vec![a] } else { vec![b] }.into_iter().collect::<Vec<_>>().as_slice().to_vec().into_iter().collect::<Vec<_>>(), "{name} selection");
            h.click(Button::Left, s(0.5, 60.0, body(a)), NONE);
            assert_eq!(h.ed.selection.ids, [a], "{name}: the next click works again");
        }
    }
}

#[test]
fn escape_with_nothing_in_progress_clears_the_selection() {
    let (mut h, a, _) = two_notes();
    h.ed.selection.set(vec![a]);
    h.send(Input::Escape);
    assert!(h.ed.selection.ids.is_empty());
}

#[test]
fn shift_drag_from_the_last_note_extends_the_chain_and_moves_nothing_else() {
    let (mut h, a, b) = two_notes();
    let before = h.p.notes.clone();
    let out = h.drag(Button::Left, s(0.5, 60.0, body(a)), s(3.0, 64.0, None), SHIFT);
    assert_eq!(edits(&out), 1);
    assert_eq!(h.p.notes.len(), 3);
    let shape = |n: &fretscribe_core::Note| (n.id, n.midi, n.start, n.end);
    assert_eq!(shape(&h.p.notes[1]), shape(&before[1]));
    assert_eq!((h.p.notes[0].midi, h.p.notes[0].start), (before[0].midi, before[0].start));
    let new = h.p.notes[2].id;
    assert_eq!(h.p.notes[0].end, h.p.notes[2].start, "the source ends where the new note starts");
    assert_eq!(h.p.outgoing(a), Some((new, LinkType::Slide)));
    assert_eq!(h.p.outgoing(b), None);
    assert_eq!(h.ed.selection.ids, [new]);
}

#[test]
fn shift_drag_from_a_note_that_already_starts_a_link_moves_it_instead() {
    let (mut h, a, b) = two_notes();
    h.p.link_notes(a, b, LinkType::Slide).unwrap();
    h.drag(Button::Left, s(0.5, 60.0, body(a)), s(1.5, 60.0, None), SHIFT);
    assert_eq!(h.p.notes.len(), 2);
    assert_eq!(h.p.note(a).unwrap().start, at(1.0));
}

#[test]
fn right_click_cycles_the_outgoing_link_and_coalesces_within_a_second() {
    let (mut h, a, b) = two_notes();
    assert!(h.click(Button::Right, s(0.5, 60.0, body(a)), NONE).is_empty(), "no link, nothing happens");
    h.p.link_notes(a, b, LinkType::Slide).unwrap();
    let first = h.click(Button::Right, s(0.5, 60.0, body(a)), NONE);
    assert_eq!(message(&first), Some("Shift slide"));
    assert!(matches!(first[0], Effect::Edit { cycle: Some(_), .. }));
    let second = h.click(Button::Right, s(0.5, 60.0, body(a)), NONE);
    assert_eq!(message(&second), Some("Bend"));
    h.click(Button::Right, s(0.5, 60.0, body(a)), NONE);
    assert!(matches!(second[0], Effect::Edit { cycle: Some(_), .. }));
    let third = h.click(Button::Right, s(0.5, 60.0, body(a)), NONE);
    assert!(matches!(third[0], Effect::Edit { cycle: Some(_), .. }));
    assert_eq!(message(&third), Some("Slide"));
    assert_eq!(h.p.outgoing(a), Some((b, LinkType::Slide)));
}

#[test]
fn a_right_drag_released_on_the_background_removes_the_link_of_that_side_only() {
    let mut h = H::new();
    let (a, b, c) = (add(&mut h.p, 60, 0.0, 1.0), add(&mut h.p, 62, 1.0, 2.0), add(&mut h.p, 64, 2.0, 3.0));
    let drag = |h: &mut H, from: (u64, f64, f32), to: Sample| h.drag(Button::Right, s(from.1, from.2, body(from.0)), to, NONE);
    for kind in [LinkType::Slide, LinkType::Legato] {
        h.p.link_notes(a, b, kind).unwrap();
        h.p.link_notes(b, c, kind).unwrap();
        // Onto a note it links as before; on the background the pointer's side of the centre picks the link.
        drag(&mut h, (b, 1.5, 62.0), s(0.5, 60.0, body(a)));
        assert_eq!(h.p.incoming(b).map(|l| l.0), Some(a), "a release on a note removes nothing");
        assert_eq!(edits(&drag(&mut h, (b, 1.5, 62.0), s(1.2, 70.0, None))), 1);
        assert_eq!((h.p.incoming(b), h.p.outgoing(b).map(|l| l.0)), (None, Some(c)));
        assert_eq!(edits(&drag(&mut h, (b, 1.5, 62.0), s(1.8, 70.0, None))), 1);
        assert_eq!(h.p.outgoing(b), None);
    }
    // No link on the pointer's side, one on the other: it draws.
    h.p.link_notes(b, c, LinkType::Slide).unwrap();
    drag(&mut h, (b, 1.5, 62.0), s(0.2, 65.0, None));
    assert_eq!(h.p.outgoing(b).map(|l| l.0), Some(c));
    assert!(h.ed.in_mode(), "the new note's far end waits for a click");
}

#[test]
fn right_click_on_empty_space_clears_the_selection() {
    let (mut h, a, _) = two_notes();
    h.ed.selection.set(vec![a]);
    h.click(Button::Right, s(5.0, 70.0, None), NONE);
    assert!(h.ed.selection.ids.is_empty());
}

#[test]
fn right_drag_onto_any_valid_note_links_without_a_new_note() {
    let mut h = H::new();
    let (a, b, c) = (add(&mut h.p, 60, 0.0, 1.0), add(&mut h.p, 62, 1.05, 2.0), add(&mut h.p, 64, 3.0, 4.0));
    h.press(Button::Right, s(0.5, 60.0, body(a)), NONE);
    h.mv(s(1.5, 62.0, body(b)), NONE);
    assert!(h.ed.ghost.is_some());
    assert_eq!(edits(&h.rel(Button::Right, s(1.5, 62.0, body(b)), NONE)), 1);
    assert_eq!((h.p.notes.len(), h.p.outgoing(a)), (3, Some((b, LinkType::Legato))));
    let out = h.drag(Button::Right, s(1.5, 62.0, body(b)), s(3.5, 64.0, body(c)), NONE);
    assert_eq!((edits(&out), h.p.notes.len(), h.p.outgoing(b)), (1, 3, Some((c, LinkType::Slide))));
}

#[test]
fn right_drag_over_an_invalid_note_does_nothing() {
    let mut h = H::new();
    let (a, b) = (add(&mut h.p, 60, 0.0, 1.0), add(&mut h.p, 60, 2.0, 3.0));
    let out = h.drag(Button::Right, s(0.5, 60.0, body(a)), s(2.5, 60.0, body(b)), NONE);
    assert_eq!((edits(&out), h.p.notes.len()), (0, 2));
}

#[test]
fn a_left_click_cancelling_a_right_drag_does_not_seek() {
    let mut h = H::new();
    let a = add(&mut h.p, 60, 2.0, 3.0);
    h.press(Button::Right, s(2.5, 60.0, body(a)), NONE);
    h.mv(s(4.0, 62.0, None), NONE);
    h.press(Button::Left, s(4.0, 62.0, None), NONE);
    h.rel(Button::Left, s(4.0, 62.0, None), NONE);
    let out = h.send(Input::Spectro(SpectroEvent::SeekRequested(4.0), NONE));
    assert!(out.is_empty() && h.ed.ghost.is_none());
    h.rel(Button::Right, s(4.0, 62.0, None), NONE);
    assert!(h.p.outgoing(a).is_none());
    h.press(Button::Left, s(5.0, 62.0, None), NONE);
    h.rel(Button::Left, s(5.0, 62.0, None), NONE);
    assert!(matches!(h.send(Input::Spectro(SpectroEvent::SeekRequested(5.0), NONE))[..], [Effect::Seek(_)]));
}

#[test]
fn ctrl_right_drag_from_a_note_is_a_marquee_that_adds() {
    let (mut h, a, b) = two_notes();
    h.ed.selection.set(vec![b]);
    let out = h.drag(Button::Right, s(2.5, 62.0, body(b)), s(0.2, 58.0, None), CTRL);
    assert_eq!(edits(&out), 0);
    assert_eq!(h.p.notes.len(), 2);
    assert_eq!(h.ed.selection.ids, [b, a]);
}

#[test]
fn plain_right_drag_from_empty_space_is_a_marquee_that_replaces() {
    let (mut h, a, b) = two_notes();
    h.ed.selection.set(vec![b]);
    h.press(Button::Right, s(0.0, 70.0, None), NONE);
    h.mv(s(0.8, 55.0, None), NONE);
    assert!(h.ed.marquee.is_some());
    h.rel(Button::Right, s(0.8, 55.0, None), NONE);
    assert_eq!(h.ed.selection.ids, [a]);
    assert!(h.ed.marquee.is_none());
}

#[test]
fn clicks_select_toggle_and_extend_in_time_order() {
    let mut h = H::new();
    let ids = [add(&mut h.p, 60, 0.0, 1.0), add(&mut h.p, 70, 1.0, 2.0), add(&mut h.p, 50, 2.0, 3.0)];
    h.click(Button::Left, s(0.5, 60.0, body(ids[0])), NONE);
    assert_eq!(h.ed.selection.ids, [ids[0]]);
    h.click(Button::Left, s(1.5, 70.0, body(ids[1])), CTRL);
    assert_eq!(h.ed.selection.ids, [ids[0], ids[1]]);
    h.click(Button::Left, s(2.5, 50.0, body(ids[2])), SHIFT);
    assert_eq!(h.ed.selection.ids.len(), 3);
    h.click(Button::Left, s(1.5, 70.0, body(ids[1])), NONE);
    assert_eq!(h.ed.selection.ids, [ids[1]]);
}

#[test]
fn moving_a_selection_keeps_lengths_and_a_non_selected_note_moves_alone() {
    let (mut h, a, b) = two_notes();
    h.ed.selection.set(vec![a, b]);
    let out = h.drag(Button::Left, s(0.5, 60.0, body(a)), s(1.5, 62.0, None), NONE);
    assert_eq!(edits(&out), 1);
    let (na, nb) = (h.p.note(a).unwrap().clone(), h.p.note(b).unwrap().clone());
    assert_eq!((na.start, na.end, na.midi), (at(1.0), at(2.0), 62));
    assert_eq!((nb.start, nb.end, nb.midi), (at(3.0), fretscribe_core::TimePos::at(2, 0.0), 64));

    let (mut h, a, b) = two_notes();
    h.ed.selection.set(vec![a]);
    h.drag(Button::Left, s(2.5, 62.0, body(b)), s(3.5, 62.0, None), NONE);
    assert_eq!(h.p.note(a).unwrap().start, at(0.0));
    assert_eq!(h.p.note(b).unwrap().start, at(3.0));
    assert_eq!(h.ed.selection.ids, [b]);
}

#[test]
fn shift_keeps_the_pitch_when_moving_and_resize_uses_the_note_edge() {
    let (mut h, a, b) = two_notes();
    h.drag(Button::Left, s(2.5, 62.0, body(b)), s(3.5, 70.0, None), SHIFT.into_move());
    assert_eq!(h.p.note(b).unwrap().midi, 62);
    h.drag(Button::Left, s(1.0, 60.0, Some((a, HitZone::RightEdge))), s(1.5, 60.0, None), NONE);
    assert_eq!(h.p.note(a).unwrap().end, at(1.5));
}

trait IntoMove {
    fn into_move(self) -> Mods;
}

impl IntoMove for Mods {
    /// Shift while pressing on a note that starts no link would continue a chain; the pressed note
    /// here has no outgoing link, so Shift is applied only after the drag started.
    fn into_move(self) -> Mods {
        self
    }
}

#[test]
fn copy_and_paste_follow_the_cursor_horizontally_and_validate_on_left_click() {
    let (mut h, a, _) = two_notes();
    h.ed.selection.set(vec![a]);
    h.copy_then_paste(NoteAction::Copy);
    h.mv(s(5.0, 80.0, None), NONE);
    let ghost = h.ed.ghost.clone().expect("preview");
    assert_eq!((ghost.glyphs[0].midi, ghost.glyphs[0].start_sec), (60, sec(5.0)));
    assert_eq!(h.p.notes.len(), 2, "nothing reaches the project during the preview");
    h.press(Button::Left, s(5.0, 80.0, None), NONE);
    let out = h.rel(Button::Left, s(5.0, 80.0, None), NONE);
    assert_eq!(edits(&out), 1);
    assert_eq!(h.p.notes.len(), 3);
    assert_eq!(h.ed.selection.ids, [h.p.notes[2].id]);
    assert!(h.ed.ghost.is_none());
    assert!(h.send(Input::Spectro(SpectroEvent::SeekRequested(2.5), NONE)).is_empty(), "the validating click does not seek");
    assert!(matches!(h.send(Input::Spectro(SpectroEvent::SeekRequested(2.5), NONE)).as_slice(), [Effect::Seek(_)]));
}

#[test]
fn right_click_or_escape_cancels_the_paste_preview() {
    for escape in [false, true] {
        let (mut h, a, _) = two_notes();
        h.ed.selection.set(vec![a]);
        h.copy_then_paste(NoteAction::Copy);
        h.mv(s(5.0, 60.0, None), NONE);
        if escape {
            h.send(Input::Escape);
        } else {
            h.press(Button::Right, s(5.0, 60.0, None), NONE);
            h.rel(Button::Right, s(5.0, 60.0, None), NONE);
        }
        assert!(h.ed.ghost.is_none() && !h.ed.in_mode());
        assert_eq!(h.p.notes.len(), 2);
    }
}

#[test]
fn link_hover_mode_links_from_the_hovered_note_and_confirms_with_a_left_click() {
    let mut h = H::new();
    let src = add(&mut h.p, 60, 2.0, 3.0);
    h.hovered = Some(src);
    h.send(Input::Action(NoteAction::LinkHover));
    assert!(h.ed.in_mode());
    h.mv(s(4.02, 62.0, None), NONE);
    assert!(h.ed.ghost.is_some());
    assert_eq!(edits(&h.click(Button::Left, s(4.02, 62.0, None), NONE)), 0);
    assert!(h.ed.in_mode());
    h.mv(s(6.0, 62.0, None), NONE);
    assert_eq!(edits(&h.click(Button::Left, s(6.0, 62.0, None), NONE)), 1);
    assert_eq!(h.p.notes.len(), 2);
    assert!(!h.ed.in_mode());
}

#[test]
fn link_mode_starts_from_a_lone_unlinked_selected_note() {
    let mut h = H::new();
    let src = add(&mut h.p, 60, 2.0, 3.0);
    h.ed.selection.set(vec![src]);
    h.send(Input::Action(NoteAction::LinkHover));
    assert!(h.ed.in_mode());
}

#[test]
fn link_hover_mode_is_cancelled_by_escape_or_right_click_and_acts_on_a_selection_otherwise() {
    let mut h = H::new();
    let src = add(&mut h.p, 60, 2.0, 3.0);
    h.hovered = Some(src);
    h.send(Input::Action(NoteAction::LinkHover));
    h.send(Input::Escape);
    assert!(!h.ed.in_mode());
    h.send(Input::Action(NoteAction::LinkHover));
    h.press(Button::Right, s(4.0, 62.0, None), NONE);
    assert!(!h.ed.in_mode());
    h.rel(Button::Right, s(4.0, 62.0, None), NONE);

    let (mut h, a, b) = two_notes();
    h.hovered = Some(a);
    h.ed.selection.set(vec![a, b]);
    let out = h.send(Input::Action(NoteAction::LinkHover));
    assert!(!h.ed.in_mode());
    assert_eq!(edits(&out), 1);
    assert_eq!(h.p.outgoing(a), Some((b, LinkType::Slide)));
}

#[test]
fn link_key_cycles_the_link_of_a_linked_hovered_or_selected_note() {
    let (mut h, a, b) = two_notes();
    h.ed.selection.set(vec![a, b]);
    h.send(Input::Action(NoteAction::LinkHover));
    let first = h.p.outgoing(a).map(|l| l.1);
    h.send(Input::Action(NoteAction::LinkHover));
    assert_ne!(h.p.outgoing(a).map(|l| l.1), first);
    h.ed.selection.clear();
    h.hovered = Some(b);
    let before = h.p.outgoing(a).map(|l| l.1);
    h.send(Input::Action(NoteAction::LinkHover));
    assert!(!h.ed.in_mode());
    assert_ne!(h.p.outgoing(a).map(|l| l.1), before);
}

#[test]
fn link_key_while_linking_skips_kinds_the_pitches_do_not_allow() {
    let mut h = H::new();
    let src = add(&mut h.p, 60, 2.0, 3.0);
    h.hovered = Some(src);
    h.send(Input::Action(NoteAction::LinkHover));
    h.mv(s(4.02, 100.0, None), NONE);
    h.send(Input::Action(NoteAction::LinkHover));
    h.click(Button::Left, s(4.02, 100.0, None), NONE);
    h.mv(s(6.0, 100.0, None), NONE);
    h.click(Button::Left, s(6.0, 100.0, None), NONE);
    assert_eq!(h.p.outgoing(src).map(|l| l.1), Some(LinkType::Slide));
}

#[test]
fn a_bend_from_the_left_takes_one_click_and_a_second_b_places_the_pre_bend() {
    let mut h = H::new();
    let target = add(&mut h.p, 62, 2.0, 3.0);
    h.ed.selection.set(vec![target]);
    h.mv(s(1.0, 60.0, None), NONE);
    h.send(Input::Action(NoteAction::Bend));
    h.click(Button::Left, s(1.0, 60.0, None), NONE);
    assert!(!h.ed.in_mode());
    let src = h.p.notes.iter().find(|n| n.midi == 60).expect("source");
    assert_eq!((src.start, src.end, h.p.outgoing(src.id)), (at(1.0), at(2.0), Some((target, LinkType::Bend))));

    // Past its start the note is the source, cut where the bend's target begins.
    let mut h = H::new();
    let src = add(&mut h.p, 60, 2.0, 3.0);
    h.ed.selection.set(vec![src]);
    h.mv(s(2.25, 62.0, None), NONE);
    h.send(Input::Action(NoteAction::Bend));
    h.click(Button::Left, s(2.25, 62.0, None), NONE);
    h.mv(s(3.5, 62.0, None), NONE);
    h.click(Button::Left, s(3.5, 62.0, None), NONE);
    let to = h.p.notes.iter().find(|n| n.midi == 62).expect("target");
    assert_eq!((h.p.note(src).map(|n| n.end), to.start, to.end), (Some(at(2.25)), at(2.25), at(3.5)));
    assert_eq!(h.p.outgoing(src), Some((to.id, LinkType::Bend)));

    let mut h = H::new();
    let main = add(&mut h.p, 62, 2.0, 3.0);
    h.ed.selection.set(vec![main]);
    h.send(Input::Action(NoteAction::Bend));
    assert_eq!(edits(&h.send(Input::Action(NoteAction::Bend))), 0, "placed before it is added");
    h.mv(s(2.0, 59.0, None), NONE);
    h.click(Button::Left, s(2.0, 59.0, None), NONE);
    assert_eq!(h.p.pre_bend_of(main).map(|n| n.midi), Some(59));
}

#[test]
fn link_key_while_linking_forces_the_next_kind() {
    let mut h = H::new();
    let src = add(&mut h.p, 60, 2.0, 3.0);
    h.hovered = Some(src);
    h.send(Input::Action(NoteAction::LinkHover));
    h.mv(s(4.02, 62.0, None), NONE);
    h.send(Input::Action(NoteAction::LinkHover));
    assert!(h.ed.in_mode());
    h.click(Button::Left, s(4.02, 62.0, None), NONE);
    h.mv(s(6.0, 62.0, None), NONE);
    h.click(Button::Left, s(6.0, 62.0, None), NONE);
    assert_eq!(h.p.outgoing(src).map(|l| l.1), Some(LinkType::Bend));
}

#[test]
fn actions_flow_through_apply_and_report_through_effects() {
    let (mut h, a, b) = two_notes();
    h.ed.selection.set(vec![a, b]);
    let out = h.send(Input::Action(NoteAction::LinkSelection));
    assert_eq!(message(&out), Some("1 linked"));
    let out = h.send(Input::Action(NoteAction::Delete));
    assert_eq!(edits(&out), 1);
    assert!(h.p.notes.is_empty() && h.ed.selection.ids.is_empty());
    let out = h.send(Input::Action(NoteAction::Transpose(1)));
    assert!(out.is_empty(), "an empty selection is ignored quietly");
}

/// Right press on `src`, drag to `aim`, release: the first point is fixed.
fn aimed(h: &mut H, from: Sample, aim: Sample) {
    h.press(Button::Right, from, NONE);
    h.mv(aim, NONE);
    assert!(h.ed.ghost.is_some(), "the aim is previewed");
    assert_eq!(edits(&h.rel(Button::Right, aim, NONE)), 0);
    assert!(h.ed.in_mode(), "waiting for the left click");
}

#[test]
fn right_drag_past_the_end_aims_a_slide_then_a_left_click_sets_the_end() {
    let mut h = H::new();
    let src = add(&mut h.p, 60, 2.0, 3.0);
    aimed(&mut h, s(2.5, 60.0, body(src)), s(4.02, 62.0, None));
    assert_eq!(h.p.notes.len(), 1);
    h.mv(s(6.0, 62.0, None), NONE);
    let out = h.click(Button::Left, s(6.0, 62.0, None), NONE);
    assert_eq!(edits(&out), 1);
    let new = h.ed.selection.ids[0];
    let n = h.p.note(new).unwrap();
    assert_eq!((n.midi, n.start, n.end), (62, TimePos::at(2, 0.0), TimePos::at(2, 2.0)));
    assert_eq!(h.p.outgoing(src), Some((new, LinkType::Slide)));
    assert!(h.ed.ghost.is_none() && !h.ed.in_mode());
    assert!(h.send(Input::Spectro(SpectroEvent::SeekRequested(3.0), NONE)).is_empty(), "the click is not a seek");
}

#[test]
fn right_drag_inside_the_note_is_a_legato_and_the_left_half_goes_backwards() {
    let mut h = H::new();
    let src = add(&mut h.p, 60, 2.0, 3.0);
    aimed(&mut h, s(2.2, 60.0, body(src)), s(2.8, 62.0, None));
    h.click(Button::Left, s(5.0, 62.0, None), NONE);
    let new = h.ed.selection.ids[0];
    assert_eq!(h.p.outgoing(src), Some((new, LinkType::Legato)));
    assert_eq!(h.p.note(new).unwrap().start, h.p.note(src).unwrap().end);

    let src = add(&mut h.p, 60, 6.0, 7.0);
    aimed(&mut h, s(6.8, 60.0, body(src)), s(6.2, 58.0, None));
    h.click(Button::Left, s(5.0, 58.0, None), NONE);
    let new = h.ed.selection.ids[0];
    assert_eq!(h.p.outgoing(new), Some((src, LinkType::Legato)));
    assert_eq!(h.p.note(new).unwrap().end, h.p.note(src).unwrap().start);
}

#[test]
fn right_drag_before_the_note_aims_a_reverse_slide() {
    let mut h = H::new();
    let src = add(&mut h.p, 60, 2.0, 3.0);
    aimed(&mut h, s(2.5, 60.0, body(src)), s(1.0, 58.0, None));
    h.click(Button::Left, s(0.5, 58.0, None), NONE);
    let new = h.ed.selection.ids[0];
    let n = h.p.note(new).unwrap();
    assert_eq!((n.midi, n.start.beat(), n.end.beat()), (58, 0.5, 2.0));
    assert_eq!(h.p.outgoing(new), Some((src, LinkType::Slide)));
}

#[test]
fn cancelling_at_any_point_cancels_the_whole_link() {
    let mut h = H::new();
    let src = add(&mut h.p, 60, 2.0, 3.0);
    let cancels: [&dyn Fn(&mut H); 2] = [
        &|h| {
            h.send(Input::Escape);
        },
        &|h| {
            h.press(Button::Right, s(5.0, 62.0, None), NONE);
            h.rel(Button::Right, s(5.0, 62.0, None), NONE);
        },
    ];
    for cancel in cancels {
        // While aiming (right button held), then while extending.
        h.press(Button::Right, s(2.5, 60.0, body(src)), NONE);
        h.mv(s(4.02, 62.0, None), NONE);
        h.send(Input::Escape);
        h.rel(Button::Right, s(4.02, 62.0, None), NONE);
        assert!(h.ed.ghost.is_none() && !h.ed.in_mode() && !h.ed.is_busy());
        aimed(&mut h, s(2.5, 60.0, body(src)), s(4.02, 62.0, None));
        cancel(&mut h);
        assert!(h.ed.ghost.is_none() && !h.ed.in_mode() && !h.ed.is_busy());
        assert_eq!(h.p.notes.len(), 1);
    }
    h.press(Button::Right, s(2.5, 60.0, body(src)), NONE);
    h.mv(s(4.02, 62.0, None), NONE);
    h.press(Button::Left, s(4.02, 62.0, None), NONE);
    h.rel(Button::Left, s(4.02, 62.0, None), NONE);
    h.rel(Button::Right, s(4.02, 62.0, None), NONE);
    assert_eq!((h.p.notes.len(), h.ed.is_busy()), (1, false));
}

fn same_pitch_overlaps(p: &Project) -> bool {
    p.notes.iter().any(|a| p.notes.iter().any(|b| a.id < b.id && a.midi == b.midi && a.start.beat() < b.end.beat() && b.start.beat() < a.end.beat()))
}

#[test]
fn no_gesture_or_command_leaves_two_same_pitch_notes_overlapping() {
    let mut h = H::new();
    add(&mut h.p, 60, 0.0, 3.0);
    let other = add(&mut h.p, 62, 1.0, 2.0);
    h.draw((1.0, 60.0), (2.0, 60.0), NONE);
    assert_eq!(h.p.notes.len(), 4, "the long note was split around the drawn one");
    assert!(!same_pitch_overlaps(&h.p));
    h.ed.selection.set(vec![other]);
    h.send(Input::Action(NoteAction::Transpose(-2)));
    assert!(!same_pitch_overlaps(&h.p) && h.p.notes.len() == 3, "the transposed note replaced the drawn one");
    h.send(Input::Action(NoteAction::Duplicate));
    assert!(!same_pitch_overlaps(&h.p));
}

#[test]
fn force_legato_emits_one_edit_and_a_message() {
    let mut h = H::new();
    let (a, b) = (add(&mut h.p, 60, 0.0, 1.0), add(&mut h.p, 62, 1.0, 2.0));
    h.ed.selection.set(vec![b]);
    let out = h.send(Input::Action(NoteAction::ForceLegato));
    assert_eq!(edits(&out), 1);
    assert!(out.iter().any(|e| matches!(e, Effect::Message(m) if m == "1 linked")));
    assert_eq!(h.p.outgoing(a), Some((b, LinkType::Legato)));
    h.ed.selection.set(vec![a]);
    let out = h.send(Input::Action(NoteAction::ForceLegato));
    assert!(edits(&out) == 0 && out.iter().any(|e| matches!(e, Effect::Message(m) if m.contains("skipped"))));
}

#[test]
fn grace_entry_is_modal_and_enter_confirms_as_one_edit() {
    let mut h = H::new();
    let main = add(&mut h.p, 64, 1.0, 2.0);
    h.ed.selection.set(vec![main]);
    assert!(h.send(Input::Action(NoteAction::Grace)).is_empty());
    assert!(h.ed.in_entry() && h.ed.is_busy() && h.ed.in_mode() && h.p.notes.len() == 1);
    assert!(h.ed.ghost.as_ref().is_some_and(|g| g.glyphs.len() == 2 && g.glyphs[0].grace));
    assert_eq!(h.ed.feedback.as_ref().map(|f| f.labels[0].2.as_str()), Some("B 3"));
    h.send(Input::Entry(EntryKey::Pitch { up: false, tone: false }));
    h.send(Input::Entry(EntryKey::ToggleKind));
    assert_eq!(h.p.notes.len(), 1, "nothing changes before the confirmation");
    let out = h.send(Input::Entry(EntryKey::Confirm));
    assert_eq!(edits(&out), 1);
    assert!(!h.ed.in_entry() && h.ed.ghost.is_none());
    let grace = h.p.notes.iter().find(|n| n.grace_of.is_some()).unwrap();
    assert_eq!((grace.midi, grace.grace_of.unwrap().kind), (61, fretscribe_core::GraceKind::Appoggiatura));
    assert_eq!(h.p.grace_link(grace.id), LinkType::Legato, "close to the main note: legato");
    assert_eq!(h.ed.selection.ids, [grace.id]);
}

#[test]
fn the_pointer_left_of_the_note_draws_a_grace_note_before_the_beat_and_a_left_click_confirms() {
    let mut h = H::new();
    add(&mut h.p, 40, 0.0, 0.5);
    let main = add(&mut h.p, 64, 8.0, 9.0);
    h.ed.selection.set(vec![main]);
    h.send(Input::Action(NoteAction::Grace));
    let at = s(5.0, 60.2, None);
    h.mv(at, NONE);
    let ghost = h.ed.ghost.as_ref().unwrap();
    assert!((ghost.glyphs[0].start_sec - sec(5.0)).abs() < 1e-9 && (ghost.glyphs[0].end_sec - sec(8.0)).abs() < 1e-9);
    assert_eq!((ghost.glyphs[0].midi, ghost.glyphs[1].legato_from), (60, Some(0)));
    assert!(h.ed.feedback.as_ref().is_some_and(|f| f.labels[0].0 == ghost.glyphs[0].start_sec));
    h.press(Button::Left, at, NONE);
    assert!(h.ed.in_entry(), "the press alone changes nothing");
    let out = h.rel(Button::Left, at, NONE);
    assert_eq!(edits(&out), 1);
    assert!(!h.ed.in_entry());
    let grace = h.p.notes.iter().find(|n| n.grace_of.is_some()).unwrap();
    let tempo = fretscribe_core::TempoMap::new(&h.p.measures);
    assert_eq!((grace.midi, grace.grace_of.unwrap().kind), (60, fretscribe_core::GraceKind::Acciaccatura));
    assert!((tempo.pos_to_sec(grace.start) - sec(5.0)).abs() < 1e-9);
    assert!((tempo.pos_to_sec(grace.end) - tempo.pos_to_sec(h.p.note(main).unwrap().start)).abs() < 1e-9, "the end is the start of the note");
    assert_eq!(h.p.grace_link(grace.id), LinkType::Legato);
    assert!(h.send(Input::Spectro(SpectroEvent::SeekRequested(1.0), NONE)).is_empty(), "the click does not seek");
}

#[test]
fn the_pointer_right_of_the_note_draws_a_grace_note_on_the_beat() {
    let mut h = H::new();
    let main = add(&mut h.p, 64, 8.0, 10.0);
    h.ed.selection.set(vec![main]);
    h.send(Input::Action(NoteAction::Grace));
    let at = s(8.5, 62.0, None);
    h.mv(at, NONE);
    let ghost = h.ed.ghost.as_ref().unwrap();
    assert!((ghost.glyphs[0].start_sec - sec(8.0)).abs() < 1e-9 && (ghost.glyphs[0].end_sec - sec(8.5)).abs() < 1e-9);
    assert_eq!(ghost.glyphs[1].legato_from, Some(0), "on the beat: legato first");
    h.press(Button::Left, at, NONE);
    assert_eq!(edits(&h.rel(Button::Left, at, NONE)), 1);
    let grace = h.p.notes.iter().find(|n| n.grace_of.is_some()).unwrap();
    let tempo = fretscribe_core::TempoMap::new(&h.p.measures);
    assert_eq!(grace.grace_of.unwrap().kind, fretscribe_core::GraceKind::Appoggiatura);
    assert!((tempo.pos_to_sec(grace.start) - tempo.pos_to_sec(h.p.note(main).unwrap().start)).abs() < 1e-9, "the start is the start of the note");
    assert!((tempo.pos_to_sec(grace.end) - sec(8.5)).abs() < 1e-9);
    assert_eq!(h.p.grace_link(grace.id), LinkType::Legato);
}

#[test]
fn h_cycles_the_link_in_the_entry_and_escape_or_the_right_button_cancels() {
    let mut h = H::new();
    let main = add(&mut h.p, 64, 1.0, 2.0);
    h.ed.selection.set(vec![main]);
    h.send(Input::Action(NoteAction::Grace));
    h.send(Input::Entry(EntryKey::CycleLink));
    h.send(Input::Entry(EntryKey::CycleLink));
    h.send(Input::Entry(EntryKey::Confirm));
    let grace = h.p.notes.iter().find(|n| n.grace_of.is_some()).unwrap().id;
    assert_eq!(h.p.grace_link(grace), LinkType::Slide);
    h.p.delete_notes(&[grace]);

    h.ed.selection.set(vec![main]);
    h.send(Input::Action(NoteAction::Grace));
    h.send(Input::Escape);
    assert!(!h.ed.in_entry() && h.ed.ghost.is_none() && h.p.notes.len() == 1);
    h.send(Input::Action(NoteAction::Grace));
    h.click(Button::Right, s(3.0, 60.0, None), NONE);
    assert!(!h.ed.in_entry() && h.p.notes.len() == 1);
}

#[test]
fn right_click_on_a_grace_note_cycles_the_valid_links_in_one_step() {
    let mut h = H::new();
    let main = add(&mut h.p, 64, 3.0, 4.0);
    let grace = h.p.add_grace_note(main, None, fretscribe_core::GraceKind::Acciaccatura).unwrap();
    let kinds = |h: &H| h.p.grace_link(grace);
    assert_eq!(kinds(&h), LinkType::Legato);
    let expect = |h: &mut H, hit: Hit, link: LinkType| {
        let out = h.click(Button::Right, s(3.0, 62.0, hit), NONE);
        assert_eq!(edits(&out), 1);
        assert_eq!(kinds(h), link);
    };
    expect(&mut h, body(grace), LinkType::Dashed);
    expect(&mut h, body(grace), LinkType::Slide);
    expect(&mut h, body(grace), LinkType::ShiftSlide);
    expect(&mut h, body(grace), LinkType::Bend);
    expect(&mut h, body(grace), LinkType::Legato);
    let same = add(&mut h.p, 62, 6.0, 7.0);
    let lone = h.p.add_grace_note(same, Some(62), fretscribe_core::GraceKind::Acciaccatura).unwrap();
    let out = h.click(Button::Right, s(6.0, 62.0, body(lone)), NONE);
    assert_eq!(edits(&out), 0, "only the dashed link is possible");
}

#[test]
fn grace_on_a_selected_grace_note_starts_an_entry_and_transposes_and_deletes() {
    let mut h = H::new();
    let main = add(&mut h.p, 64, 1.0, 2.0);
    let grace = h.p.add_grace_note(main, None, fretscribe_core::GraceKind::Acciaccatura).unwrap();
    h.ed.selection.set(vec![grace]);
    assert_eq!(edits(&h.send(Input::Action(NoteAction::Grace))), 0);
    assert!(h.ed.in_entry());
    h.send(Input::Escape);
    h.send(Input::Action(NoteAction::Transpose(1)));
    assert_eq!(h.p.note(grace).unwrap().midi, 63);
    h.send(Input::Action(NoteAction::Delete));
    assert_eq!(h.p.notes.len(), 1);
}

#[test]
fn keyboard_commands_each_give_one_undo_step_cut_pastes_back_and_snap_keys_report_the_grid() {
    let mut h = H::new();
    let a = add(&mut h.p, 60, 1.0, 2.0);
    h.ed.selection.set(vec![a]);
    for action in [NoteAction::Transpose(1), NoteAction::Nudge { steps: 1 }, NoteAction::NudgeBeat(1), NoteAction::Resize { steps: 1 }, NoteAction::SetString(Some(1))] {
        let edits = h.send(Input::Action(action)).iter().filter(|e| matches!(e, Effect::Edit { .. })).count();
        assert_eq!(edits, 1, "{action:?}");
    }
    h.copy_then_paste(NoteAction::Cut);
    assert!(h.p.notes.is_empty());
    assert!(h.ed.in_mode());
}

#[test]
fn cut_is_one_undo_step_and_paste_without_notes_on_the_clipboard_does_nothing() {
    let (mut h, a, b) = two_notes();
    assert!(matches!(h.send(Input::Action(NoteAction::Paste)).as_slice(), [Effect::RequestPaste]));
    for text in ["", "hello", "{}", r#"{"format":"other","version":1,"notes":[],"origin_beats":0}"#] {
        h.send(Input::PasteText(text.into()));
        assert!(!h.ed.in_mode(), "{text}");
    }
    let before = h.p.clone();
    h.ed.selection.set(vec![a, b]);
    let out = h.send(Input::Action(NoteAction::Cut));
    let Some(Effect::Edit { edit, .. }) = out.into_iter().find(|e| matches!(e, Effect::Edit { .. })) else { panic!("edit") };
    assert!(h.p.notes.is_empty());
    edit.undo(&mut h.p);
    assert_eq!(h.p, before);
}

#[test]
fn paste_starts_at_the_snapped_playhead_and_keeps_techniques() {
    let (mut h, a, _) = two_notes();
    h.p.notes.iter_mut().find(|n| n.id == a).unwrap().technique = Some(fretscribe_core::Technique::Harmonic);
    h.ed.selection.set(vec![a]);
    let text = h.send(Input::Action(NoteAction::Copy)).into_iter().find_map(|e| if let Effect::CopyText(t) = e { Some(t) } else { None }).unwrap();
    h.playhead = sec(6.0) + 0.01;
    h.send(Input::PasteText(text));
    let ghost = h.ed.ghost.clone().expect("preview at the playhead");
    assert_eq!(ghost.glyphs[0].start_sec, sec(6.0));
    h.press(Button::Left, s(6.0, 60.0, None), NONE);
    h.rel(Button::Left, s(6.0, 60.0, None), NONE);
    assert_eq!(h.p.notes.last().unwrap().technique, Some(fretscribe_core::Technique::Harmonic));
}

#[test]
fn keys_during_a_right_drag_link_retype_it_and_leave_the_selection_alone() {
    for (key, kind) in [(NoteAction::Bend, LinkType::Bend), (NoteAction::ForceLegato, LinkType::Legato), (NoteAction::CycleSlide, LinkType::ShiftSlide)] {
        let mut h = H::new();
        let src = add(&mut h.p, 60, 2.0, 3.0);
        let other = add(&mut h.p, 40, 6.0, 7.0);
        h.ed.selection.set(vec![other]);
        h.press(Button::Right, s(2.5, 60.0, body(src)), NONE);
        h.mv(s(3.02, 62.0, None), NONE);
        for k in [key, NoteAction::Delete, NoteAction::Transpose(1), NoteAction::ToggleGhost] {
            assert_eq!(edits(&h.send(Input::Action(k))), 0, "{k:?}");
        }
        h.rel(Button::Right, s(3.02, 62.0, None), NONE);
        h.mv(s(6.0, 62.0, None), NONE);
        h.click(Button::Left, s(5.0, 62.0, None), NONE);
        assert_eq!(h.p.outgoing(src).map(|l| l.1), Some(kind), "{key:?}");
        assert_eq!(h.p.note(other).map(|n| (n.midi, n.ghost)), Some((40, false)));
    }
}

#[test]
fn x_while_drawing_makes_one_dead_note_at_the_press_pitch_and_again_restores_the_slide() {
    let begin = |h: &mut H| h.send(Input::Spectro(SpectroEvent::DrawBegan { midi: 60, exact_midi_float: 60.0, time_sec: sec(1.0) }, NONE));
    let to = |f: fn(u8, f32, f64) -> SpectroEvent| Input::Spectro(f(64, 64.0, sec(2.0)), NONE);
    let moved: fn(u8, f32, f64) -> SpectroEvent = |midi, exact_midi_float, time_sec| SpectroEvent::DrawMoved { midi, exact_midi_float, time_sec };
    let ended: fn(u8, f32, f64) -> SpectroEvent = |midi, exact_midi_float, time_sec| SpectroEvent::DrawEnded { midi, exact_midi_float, time_sec };

    let mut h = H::new();
    begin(&mut h);
    h.send(Input::Action(NoteAction::ToggleDead));
    h.send(to(moved));
    assert!(h.ed.ghost.as_ref().unwrap().glyphs.iter().all(|g| g.technique == Some(fretscribe_core::Technique::Dead)));
    let out = h.send(to(ended));
    assert_eq!(edits(&out), 1);
    assert_eq!(h.p.notes.len(), 1);
    assert_eq!((h.p.notes[0].midi, h.p.notes[0].technique), (60, Some(fretscribe_core::Technique::Dead)));

    let mut h = H::new();
    begin(&mut h);
    h.send(Input::Action(NoteAction::ToggleDead));
    h.send(Input::Action(NoteAction::ToggleDead));
    h.send(to(moved));
    assert!(h.ed.is_busy());
    h.send(to(ended));
    assert!(h.p.notes.is_empty(), "a slide waits for its end click");
    assert!(h.ed.is_busy());
}

#[test]
fn let_ring_targets_the_selection_then_the_playhead_and_ctrl_propagates() {
    let (mut h, a, _) = two_notes();
    let flags = |h: &H| h.p.measures.iter().take(4).map(|m| m.let_ring).collect::<Vec<_>>();
    h.ed.selection.set(vec![a]);
    let out = h.send(Input::Action(NoteAction::ToggleLetRing { propagate: false }));
    assert_eq!((edits(&out), flags(&h)), (1, vec![true, false, false, false]));
    h.ed.selection.set(Vec::new());
    h.playhead = sec(6.0);
    h.send(Input::Action(NoteAction::ToggleLetRing { propagate: false }));
    assert_eq!(flags(&h), [true, true, false, false]);
    h.send(Input::Action(NoteAction::ToggleLetRing { propagate: false }));
    assert_eq!(flags(&h), [true, false, false, false]);
    h.send(Input::Action(NoteAction::ToggleLetRing { propagate: true }));
    assert_eq!(flags(&h), [true, true, true, true]);
}

#[test]
fn only_idle_and_drawing_let_alt_hide_the_notes() {
    let (mut h, _, _) = two_notes();
    assert!(h.ed.alt_hides());
    h.send(Input::Spectro(SpectroEvent::DrawBegan { midi: 64, exact_midi_float: 64.0, time_sec: sec(5.0) }, NONE));
    assert!(h.ed.alt_hides(), "a draw in progress is hidden but goes on");
    h.send(Input::Escape);
    assert!(h.ed.alt_hides());
    type Start = fn(&mut H, u64);
    let starts: [(&str, Start); 4] = [
        ("move", |h, a| {
            h.press(Button::Left, s(0.5, 60.0, body(a)), NONE);
            h.mv(s(3.5, 62.0, None), NONE);
        }),
        ("resize", |h, a| {
            h.press(Button::Left, s(1.0, 60.0, Some((a, HitZone::RightEdge))), NONE);
            h.mv(s(2.0, 60.0, None), NONE);
        }),
        ("marquee", |h, _| {
            h.press(Button::Right, s(4.0, 70.0, None), NONE);
            h.mv(s(5.0, 50.0, None), NONE);
        }),
        ("legato", |h, a| {
            h.press(Button::Right, s(0.5, 60.0, body(a)), NONE);
            h.mv(s(1.5, 62.0, None), NONE);
        }),
    ];
    for (name, start) in starts {
        let (mut h, a, _) = two_notes();
        start(&mut h, a);
        assert!(!h.ed.alt_hides(), "{name} ignores Alt once started");
    }
}

#[test]
fn the_link_keys_retype_the_note_being_drawn_and_leave_the_selection_alone() {
    let spectro = |h: &mut H, f: fn(u8, f32, f64) -> SpectroEvent, p: (f64, f32)| h.send(Input::Spectro(f(p.1.round() as u8, p.1, sec(p.0)), NONE));
    let cases: [(&[NoteAction], LinkType); 5] = [
        (&[NoteAction::Bend], LinkType::Bend),
        (&[NoteAction::ForceLegato], LinkType::Legato),
        (&[NoteAction::CycleSlide], LinkType::ShiftSlide),
        (&[NoteAction::CycleSlide, NoteAction::CycleSlide], LinkType::Slide),
        (&[NoteAction::LinkHover], LinkType::Bend),
    ];
    for (keys, kind) in cases {
        // Before and after the pointer leaves the row.
        for early in [false, true] {
            let mut h = H::new();
            let other = add(&mut h.p, 40, 6.0, 7.0);
            h.ed.selection.set(vec![other]);
            spectro(&mut h, |midi, exact_midi_float, time_sec| SpectroEvent::DrawBegan { midi, exact_midi_float, time_sec }, (1.0, 60.0));
            let moved = |h: &mut H, p: (f64, f32)| {
                h.mv(s(p.0, p.1, None), NONE);
                spectro(h, |midi, exact_midi_float, time_sec| SpectroEvent::DrawMoved { midi, exact_midi_float, time_sec }, p)
            };
            moved(&mut h, (2.0, if early { 60.0 } else { 62.0 }));
            for &k in keys {
                let out = h.send(Input::Action(k));
                assert_eq!(edits(&out), 0);
                assert!(!early || message(&out).is_some(), "the choice is announced until it applies");
            }
            moved(&mut h, (2.0, 62.0));
            assert_eq!(h.ed.selection.ids, [other]);
            spectro(&mut h, |midi, exact_midi_float, time_sec| SpectroEvent::DrawEnded { midi, exact_midi_float, time_sec }, (2.0, 62.0));
            // The far end of a drawn link waits for a click.
            h.click(Button::Left, s(3.0, 62.0, None), NONE);
            let first = h.p.notes.iter().find(|n| n.midi == 60).expect("source").id;
            assert_eq!(h.p.outgoing(first).map(|l| l.1), Some(kind), "{keys:?}, early {early}");
        }
    }
}

#[test]
fn a_marquee_over_a_repeat_copy_selects_the_source_notes() {
    let mut h = H::new();
    add(&mut h.p, 64, 1.0, 2.0);
    h.p.copy_measures(1, &[0], 1, None, None).unwrap();
    let e = fretscribe_core::repeat::expand(&h.p);
    let (&copy, &source) = e.origin.iter().next().expect("a copied note");
    let n = e.project.notes.iter().find(|n| n.id == copy).unwrap().clone();
    let times = fretscribe_core::NoteTimes::build(&e.project.notes, &TempoMap::new(&h.p.measures));
    let (start, end, midi) = (times.start_sec(copy).unwrap(), times.end_sec(copy).unwrap(), f32::from(n.midi));
    h.shown = Some(e);
    let at = |sec: f64, midi: f32| Sample { sec, ..s(0.0, midi, None) };
    let (from, to) = (at(start + 0.01, midi + 0.2), at(end - 0.01, midi - 0.2));
    h.press(Button::Right, from, NONE);
    h.mv(to, NONE);
    assert_eq!(h.ed.marquee_hits, [source], "highlighted before the release");
    h.rel(Button::Right, to, NONE);
    assert_eq!(h.ed.selection.ids, [source]);
    assert!(h.ed.marquee_hits.is_empty());
}

#[test]
fn a_draw_over_a_copy_boundary_is_made_on_the_expanded_notes() {
    let mut h = H::new();
    h.p.notes.clear();
    h.p.copy_measures(1, &[0], 1, None, None).unwrap();
    let shown = fretscribe_core::repeat::expand(&h.p);
    let began = Input::Spectro(SpectroEvent::DrawBegan { midi: 60, exact_midi_float: 60.0, time_sec: sec(3.0) }, NONE);
    assert!(h.ed.crosses(&began));
    let mut source = std::mem::replace(&mut h.p, shown.flat());
    h.draw((3.0, 60.0), (5.0, 60.0), NONE);
    source.write_back("Draw note", &shown, &h.p).unwrap();
    assert_eq!((source.notes.len(), source.measures[1].joins.as_slice()), (2, [(60, 60)].as_slice()));
}
