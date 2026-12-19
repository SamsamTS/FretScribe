//! egui to editor: turns the frame's pointer, keys and spectrogram events into `Input`s.

use egui::{Context, CursorIcon, Event, Key, PointerButton, Pos2, Rect};
use fretscribe_core::{Note, NoteTimes};

use super::editor::{Button, Input, Mods, NoteEditor, Sample};
use super::{EntryKey, Keymap, NoteAction};
use crate::spectro::{HitZone, NoteScene, SpectroEvent, SpectroGeometry};

pub struct SourcePointer<'a> {
    pub geometry: SpectroGeometry,
    /// See `LanePointer::visible`.
    pub visible: Rect,
    pub scene: &'a NoteScene,
    pub hovered_note: Option<(u64, HitZone)>,
    pub pitch_ruler: Rect,
    pub notes: &'a [Note],
    pub times: &'a NoteTimes,
}

pub struct Collected {
    pub inputs: Vec<Input>,
    /// A note was double-clicked: open the exact-edit popup for it.
    pub open_exact: Option<u64>,
}

fn mods_of(ctx: &Context) -> Mods {
    ctx.input(|i| Mods { shift: i.modifiers.shift, ctrl: i.modifiers.command })
}

/// `refine(time_sec, midi)` returns the pitch centred on the spectrogram peak (project time in,
/// the caller applies the track offset). Keys go through `keymap` and are skipped while a text field has the focus.
pub fn collect(ctx: &Context, src: &SourcePointer, spectro_events: &[SpectroEvent], editor: &NoteEditor, keymap: &Keymap, refine: &dyn Fn(f64, f32) -> f32) -> Collected {
    let mods = mods_of(ctx);
    // Alt hides the notes: no new gesture, hover, command or exact edit; what has begun goes on.
    let blocked = ctx.input(|i| i.modifiers.alt) && editor.alt_hides();
    let geo = &src.geometry;
    let hover_id = src.hovered_note.map(|h| h.0);
    // Free link points are only for the right button: a left press sees what is under them.
    let sample = |pos: Pos2, dots: bool| {
        let (midi, sec) = (geo.y_to_midi(pos.y), geo.x_to_sec(pos.x).max(0.0));
        Sample { pos, sec, midi, refined: refine(sec, midi), hit: src.scene.hit(pos, hover_id.filter(|_| dots)) }
    };
    let key = crate::kit::uid("note-editor-pressed");
    let mut pressed: [bool; 2] = ctx.data(|d| d.get_temp(key)).unwrap_or_default();
    let pos = ctx.input(|i| i.pointer.latest_pos());
    let inside = |p: Pos2| src.visible.contains(p) && !src.pitch_ruler.contains(p);
    let buttons = [(PointerButton::Primary, Button::Left), (PointerButton::Secondary, Button::Right)];
    let mut inputs = Vec::new();

    for (i, (pb, button)) in buttons.iter().enumerate() {
        if let Some(p) = pos.filter(|p| !blocked && inside(*p) && ctx.input(|inp| inp.pointer.button_pressed(*pb))) {
            pressed[i] = true;
            inputs.push(Input::Press { button: *button, at: sample(p, *button == Button::Right), mods });
        }
    }
    // A paste preview keeps its playhead start until the pointer enters the lane.
    if let Some(p) = pos.filter(|p| !blocked && pressed.iter().any(|d| *d) || (editor.in_mode() && (inside(*p) || !editor.is_pasting()))) {
        inputs.push(Input::Move { at: sample(p, true), mods });
    }
    for (i, (pb, button)) in buttons.iter().enumerate() {
        if pressed[i] && ctx.input(|inp| inp.pointer.button_released(*pb)) {
            pressed[i] = false;
            if let Some(p) = pos {
                inputs.push(Input::Release { button: *button, at: sample(p, true), mods });
            }
        }
    }
    ctx.data_mut(|d| d.insert_temp(key, pressed));

    let on_edge = matches!(src.hovered_note, Some((_, HitZone::LeftEdge | HitZone::RightEdge)));
    if editor.is_resizing() || (on_edge && !editor.is_busy() && !editor.in_mode()) {
        ctx.set_cursor_icon(CursorIcon::ResizeHorizontal);
    }

    let mut cancelled = false;
    for event in spectro_events {
        let mut event = event.clone();
        if let SpectroEvent::DrawBegan { exact_midi_float, time_sec, .. } | SpectroEvent::DrawMoved { exact_midi_float, time_sec, .. } | SpectroEvent::DrawEnded { exact_midi_float, time_sec, .. } =
            &mut event
        {
            // Refined within the clicked lane: a peak just across the edge must not move the note to the neighbour.
            let lane = exact_midi_float.round();
            *exact_midi_float = refine(*time_sec, *exact_midi_float).clamp(lane - 0.49, lane + 0.49);
        }
        cancelled |= event == SpectroEvent::DrawCancelled;
        inputs.push(Input::Spectro(event, mods));
    }

    if !crate::kit::typing(ctx) && editor.in_entry() {
        ctx.input(|i| {
            if i.key_pressed(Key::Escape) && !cancelled {
                inputs.push(Input::Escape);
            }
            let tone = i.modifiers.shift;
            let keys = [
                (Key::ArrowUp, EntryKey::Pitch { up: true, tone }),
                (Key::ArrowDown, EntryKey::Pitch { up: false, tone }),
                (Key::ArrowLeft, EntryKey::String { up: false }),
                (Key::ArrowRight, EntryKey::String { up: true }),
                (Key::G, EntryKey::ToggleKind),
                (Key::H, EntryKey::CycleLink),
                (Key::X, EntryKey::ToggleDead),
                (Key::Enter, EntryKey::Confirm),
            ];
            let digits = [Key::Num0, Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9];
            inputs.extend(keys.iter().filter(|(k, _)| i.key_pressed(*k)).map(|(_, e)| Input::Entry(*e)));
            inputs.extend(digits.iter().enumerate().filter(|(_, k)| i.key_pressed(**k)).map(|(d, _)| Input::Entry(EntryKey::Digit(d as u8))));
        });
    } else if !crate::kit::typing(ctx) {
        ctx.input(|i| {
            if i.key_pressed(Key::Escape) && !cancelled {
                inputs.push(Input::Escape);
            }
            let keyed = keymap.action_for(i).filter(|_| !blocked);
            // The platform may also report Ctrl+C/X/V as clipboard events: one command per press. Its text, when it
            // comes with the key, serves the paste; else the editor asks for it.
            let pasted = i.events.iter().find_map(|e| if let Event::Paste(text) = e { Some(text.clone()) } else { None }).filter(|_| !blocked);
            let events = i.events.iter().filter(|_| !blocked).filter_map(|e| match e {
                Event::Copy => Some(NoteAction::Copy),
                Event::Cut => Some(NoteAction::Cut),
                _ => None,
            });
            let keyed = keyed.filter(|a| !(pasted.is_some() && *a == NoteAction::Paste));
            inputs.extend(keyed.into_iter().chain(events.filter(|a| Some(*a) != keyed)).map(Input::Action));
            inputs.extend(pasted.map(Input::PasteText));
        });
    }
    let double = !blocked && ctx.input(|i| i.pointer.button_double_clicked(PointerButton::Primary));
    let open_exact = double
        .then(|| pos.filter(|p| inside(*p)).and_then(|p| sample(p, false).hit))
        .flatten()
        .and_then(|(id, zone)| matches!(zone, HitZone::Body | HitZone::LeftEdge | HitZone::RightEdge).then_some(id));
    Collected { inputs, open_exact }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/ui/note_editor/input.rs"]
mod tests;
