use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect};
use fretscribe_core::NoteTimes;

use super::*;
use crate::spectro::{NoteScene, SpectroGeometry};
use crate::view::{PitchView, TimelineView};

const RECT: Rect = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(800.0, 300.0));
const AT: Pos2 = Pos2::new(100.0, 100.0);

/// One frame over the source lane with `events` and `modifiers`; the inputs `collect` makes.
fn inputs(ctx: &Context, editor: &NoteEditor, modifiers: Modifiers, events: Vec<Event>) -> Vec<Input> {
    let geometry = SpectroGeometry { rect: RECT, view: TimelineView::new(0.0, 100.0), pitch: PitchView { min_midi: 40.0, max_midi: 64.0 } };
    let times = NoteTimes::default();
    let scene = NoteScene::build(&geometry, &[], &times);
    let src = SourcePointer { geometry, visible: RECT, scene: &scene, hovered_note: None, pitch_ruler: Rect::NOTHING, notes: &[], times: &times };
    let raw = RawInput { screen_rect: Some(RECT), events: [Event::ModifiersChanged(modifiers)].into_iter().chain(events).collect(), ..Default::default() };
    let mut out = Vec::new();
    let _ = ctx.run_ui(raw, |ui| out = collect(ui.ctx(), &src, &[], editor, &Keymap::default(), &|_, midi| midi).inputs);
    out
}

fn key(key: Key, modifiers: Modifiers) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
}

fn press(button: PointerButton) -> Event {
    Event::PointerButton { pos: AT, button, pressed: true, modifiers: Modifiers::ALT }
}

#[test]
fn nothing_starts_while_alt_is_held_but_escape_still_works() {
    let ctx = Context::default();
    let editor = NoteEditor::default();
    for modifiers in [Modifiers::NONE, Modifiers::ALT] {
        let alt = modifiers.alt;
        let _ = ctx.run_ui(RawInput { screen_rect: Some(RECT), events: vec![Event::PointerMoved(AT)], ..Default::default() }, |_| {});
        let events = vec![key(Key::Delete, modifiers), key(Key::Escape, modifiers), press(PointerButton::Primary), press(PointerButton::Secondary), Event::Copy];
        let got = inputs(&ctx, &editor, modifiers, events);
        let has = |f: fn(&Input) -> bool| got.iter().any(f);
        assert_eq!(has(|i| matches!(i, Input::Action(_))), !alt, "commands: {got:?}");
        assert_eq!(has(|i| matches!(i, Input::Press { .. })), !alt, "presses: {got:?}");
        assert!(has(|i| matches!(i, Input::Escape)), "Escape cancels whatever is going on: {got:?}");
    }
}
