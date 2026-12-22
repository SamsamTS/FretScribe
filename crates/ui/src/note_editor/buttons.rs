//! The compact button row of the source track head for the commands that have no gesture.

use std::collections::HashSet;

use egui::{Button, Ui};
use fretscribe_core::{LinkType, Note, Project, Technique};

use super::{Keymap, NoteAction, Selection};
use crate::kit::Tip as _;

pub struct ActionButton {
    pub action: NoteAction,
    pub label: &'static str,
    pub icon: &'static str,
    pub tooltip: String,
    pub enabled: bool,
    /// Shown pressed: every selected eligible note has the technique.
    pub active: bool,
    /// What Shift+click runs instead (the same action as the Shift chord of the feature).
    pub shift_action: Option<NoteAction>,
}

fn shift_hint(name: &str) -> String {
    format!(" Shift+click: {name}.")
}

impl ActionButton {
    /// The action a click runs.
    pub fn click_action(&self, shift: bool) -> NoteAction {
        self.shift_action.filter(|_| shift).unwrap_or(self.action)
    }

    fn shifted(mut self, action: NoteAction, name: &str) -> Self {
        self.tooltip += &shift_hint(name);
        self.shift_action = Some(action);
        self
    }
}

pub const HINT: &str = "Select notes, or hover one and press L to link (L again cycles the link type)";

pub fn action_buttons(project: &Project, selection: &Selection, keymap: &Keymap) -> Vec<ActionButton> {
    // Built once per call: the header asks every frame, and a selection may hold thousands of notes.
    let ids: HashSet<u64> = selection.ids.iter().copied().collect();
    let notes: Vec<&Note> = project.notes.iter().filter(|n| ids.contains(&n.id)).collect();
    let targets: HashSet<u64> = project.notes.iter().filter_map(|n| n.link_to).collect();
    let sources: HashSet<u64> = project.notes.iter().filter_map(|n| n.legato.map(|l| l.from)).collect();
    let strummed: HashSet<u64> = project.notes.iter().filter_map(|n| n.stroke().map(|g| g.main)).collect();
    let outgoing = |n: &Note| n.link_to.is_some() || sources.contains(&n.id);
    let has_link = notes.iter().any(|n| outgoing(n)) || notes.iter().any(|n| n.grace().is_some() && project.grace_target(n.id).is_some());
    let middle = notes.iter().any(|n| outgoing(n) && (n.legato.is_some() || targets.contains(&n.id)));
    let button = |action, label: &'static str, icon: &'static str, name: &str, enabled| {
        let tooltip = match keymap.shortcut_label(action) {
            Some(keys) => format!("{name} ({keys})"),
            None => name.to_owned(),
        };
        ActionButton { action, label, icon, tooltip, enabled, active: false, shift_action: None }
    };
    let some = !selection.ids.is_empty();
    let technique =
        |action, label, icon, name: &str, held: fn(Technique) -> bool| ActionButton { active: notes.iter().any(|n| n.technique.is_some_and(held)), ..button(action, label, icon, name, some) };
    let harmonic = technique(NoteAction::CycleHarmonic, "Harm", "harmonic", "Cycle harmonic: natural, pinch, none", |t| matches!(t, Technique::Harmonic | Technique::PinchHarmonic));
    let slap = technique(NoteAction::CycleSlap, "Slap", "slap", "Cycle tap, slap, pop, none", Technique::is_slap);
    let slap = ActionButton { label: notes.iter().find_map(|n| n.technique.filter(|t| t.is_slap())).map_or("Slap", |t| super::action::slap_name(Some(t))), ..slap };
    let dead = technique(NoteAction::ToggleDead, "Dead", "dead-note", "Toggle dead (muted) note", |t| t == Technique::Dead);
    let palm = technique(NoteAction::TogglePalmMute, "P.M.", "palm-mute", "Toggle palm mute", |t| t == Technique::PalmMute);
    let vibrato = ActionButton { active: notes.iter().any(|n| n.vibrato), ..button(NoteAction::ToggleVibrato, "Vib", "vibrato", "Toggle vibrato", some) };
    let ghost_note = ActionButton { active: notes.iter().any(|n| n.ghost), ..button(NoteAction::ToggleGhost, "Ghost", "ghost-note", "Toggle ghost note (in parentheses, played softly)", some) };
    let bent = notes.iter().any(|n| n.technique == Some(Technique::Bend) && n.link_to.is_some());
    let pre_bent = notes.iter().any(|n| project.pre_bend_of(n.id).is_some());
    let bend = ActionButton {
        active: bent || pre_bent,
        ..button(NoteAction::Bend, "Bend", if pre_bent { "prebend" } else { "bend" }, "Bend: draw one from a note; on two notes or a bend cycle bend, pre-bend + bend, off", some)
    };
    let slide_kind = notes.iter().find_map(|n| project.incoming(n.id).into_iter().chain(project.outgoing(n.id)).map(|l| l.1).find(|k| matches!(k, LinkType::Slide | LinkType::ShiftSlide)));
    let slide = ActionButton {
        active: slide_kind.is_some(),
        ..button(
            NoteAction::CycleSlide,
            "Slide",
            if slide_kind == Some(LinkType::ShiftSlide) { "link-slide-shift" } else { "link-slide" },
            "Slide into the selected notes: legato slide, shift slide, none",
            some,
        )
    };
    let unlink = |b: ActionButton| b.shifted(NoteAction::UnlinkSelection, "unlink");
    let link = match (has_link, selection.ids.len() >= 2) {
        (false, _) => unlink(button(NoteAction::LinkSelection, "Link", "link", "Link the selected notes", selection.ids.len() >= 2)),
        (true, true) => button(NoteAction::UnlinkSelection, "Unlink", "unlink", "Remove the links that start at the selected notes", true),
        (true, false) => unlink(button(NoteAction::CycleLinkType, "Type", "link-type", "Cycle the link type: slide, shift slide, bend, legato (grace notes: or none)", true)),
    };
    let grace = if notes.iter().any(|n| n.grace().is_some()) {
        button(NoteAction::FlipGraceTiming, "Swap", "grace-swap", "Swap the grace note between on and before the beat", true)
    } else if has_link {
        button(NoteAction::ToGrace, "To grace", "to-grace", "Turn the selected linked note into a grace note", true)
    } else {
        button(NoteAction::Grace, "Grace", "grace", "Add a grace note before the selected note", some)
    };
    let grace = if grace.action == NoteAction::FlipGraceTiming { grace } else { grace.shifted(NoteAction::FlipGraceTiming, "swap a grace note on or before the beat") };
    let in_stroke = notes.iter().any(|n| n.stroke().is_some() || strummed.contains(&n.id));
    let brush = ActionButton {
        active: in_stroke,
        tooltip: format!(
            "Brush stroke ({}): strum the selected chord down, up, none; {} swaps on or before the beat.",
            keymap.shortcut_label(NoteAction::CycleBrush).unwrap_or_default(),
            keymap.shortcut_label(NoteAction::FlipStrokeTiming).unwrap_or_default()
        ),
        ..button(NoteAction::CycleBrush, "Brush", "brush-stroke", "", in_stroke || selection.ids.len() >= 2)
    }
    .shifted(NoteAction::FlipStrokeTiming, "swap on or before the beat");
    vec![
        button(NoteAction::Copy, "Copy", "copy", "Copy the selected notes", some),
        button(NoteAction::Cut, "Cut", "cut", "Cut the selected notes", some),
        button(NoteAction::Paste, "Paste", "paste", "Paste the copied notes (click to place them)", true),
        button(NoteAction::Delete { bridge: false }, "Delete", "trash", "Delete the selected notes", some),
        link,
        button(NoteAction::Delete { bridge: true }, "Bridge", "bridge", "Delete and reconnect the neighbours", middle),
        button(NoteAction::ForceLegato, "H/P", "legato", "Toggle hammer-on or pull-off into the selected note", some),
        slide,
        slap,
        bend,
        dead,
        palm,
        harmonic,
        brush,
        grace,
        vibrato,
        ghost_note,
    ]
}

/// Sizes of the groups of [`action_buttons`]: editing, techniques, effects.
pub const GROUPS: [usize; 3] = [4, 9, 4];
const LINK: usize = 4;

/// The buttons of the source track header: link mode (L) instead of linking a selection.
pub fn header_tools(project: &Project, selection: &Selection, keymap: &Keymap) -> Vec<ActionButton> {
    let mut buttons = action_buttons(project, selection, keymap);
    let link = &mut buttons[LINK];
    if link.action != NoteAction::LinkSelection {
        return buttons;
    }
    link.action = NoteAction::LinkHover;
    link.enabled = true;
    link.tooltip = "Link the selected notes, or start linking from the hovered note; again to cycle the link type".to_owned();
    if let Some(keys) = keymap.shortcut_label(link.action) {
        link.tooltip += &format!(" ({keys})");
    }
    link.tooltip += &shift_hint("unlink");
    buttons
}

/// Returns the clicked command; with nothing selected only Paste (when enabled) or the hint shows.
pub fn show_action_row(ui: &mut Ui, buttons: &[ActionButton], selection: &Selection) -> Option<NoteAction> {
    let empty = selection.ids.is_empty();
    let always = |b: &ActionButton| b.enabled && matches!(b.action, NoteAction::Paste | NoteAction::ToggleLetRing { .. });
    if empty && !buttons.iter().any(always) {
        ui.small(HINT);
        return None;
    }
    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        for b in buttons.iter().filter(|b| !empty || always(b)) {
            if ui.add_enabled(b.enabled, Button::new(b.label).small().selected(b.active)).tip(&b.tooltip).clicked() {
                let (ctrl, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
                clicked = Some(match b.click_action(shift) {
                    NoteAction::ToggleLetRing { .. } => NoteAction::ToggleLetRing { propagate: ctrl },
                    action => action,
                });
            }
        }
    });
    clicked
}

#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/ui/note_editor/buttons.rs"]
mod tests;
