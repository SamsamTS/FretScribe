//! Right-click menu of a fret number: placements in their string colours, then reset and techniques.

use egui::Ui;
use fretscribe_core::{LinkType, Tuning};
use fretscribe_notation::tab::string_label;

use crate::kit::{item, section_label, separator};

use super::{string_color, MenuModel, TabEdit, TabViewEvent};

pub fn link_name(kind: LinkType) -> &'static str {
    match kind {
        LinkType::Slide => "Slide",
        LinkType::ShiftSlide => "Shift slide",
        LinkType::Bend => "Bend",
        LinkType::Legato => "Hammer-on / pull-off",
        LinkType::Tied => "Tie",
        LinkType::Dashed => "Dashed (grace)",
    }
}

/// `preview` receives the placement under the pointer so the view can draw a ghost number.
/// Returns whether an entry was chosen (the caller closes the menu).
pub(super) fn show(ui: &mut Ui, m: &MenuModel, tuning: &Tuning, preview: &mut Option<(u8, u8)>, events: &mut Vec<TabViewEvent>) -> bool {
    ui.set_width(260.0);
    ui.spacing_mut().item_spacing.y = 2.0;
    let mut chosen = false;
    let count = tuning.open_strings.len();
    let mut send = |_: &mut Ui, edit: TabEdit| {
        events.push(TabViewEvent::Edit(edit));
        chosen = true;
    };
    *preview = None;
    if m.ids.len() == 1 {
        for p in &m.placements {
            let text = if p.auto { format!("{} (auto)", p.label) } else { p.label.clone() };
            let (response, picked) = item(&text).selected(m.current == Some((p.string, p.fret))).color(string_color(usize::from(p.string), count)).show_response(ui);
            if response.hovered() {
                *preview = Some((p.string, p.fret));
            }
            if picked {
                send(ui, TabEdit::SetString { ids: m.ids.clone(), string: p.string });
            }
        }
    } else {
        section_label(ui, &format!("Move {} notes to string", m.ids.len()));
        for &s in &m.strings {
            let label = string_label(tuning, s).unwrap_or_default();
            if item(&label).check(false).color(string_color(usize::from(s), count)).show(ui) {
                send(ui, TabEdit::SetString { ids: m.ids.clone(), string: s });
            }
        }
    }
    separator(ui);
    if item("Lock placement").check(false).enabled(!m.locked || m.ids.len() > 1).show(ui) {
        send(ui, TabEdit::Lock { ids: m.ids.clone() });
    }
    if item("Reset to automatic").check(false).show(ui) {
        send(ui, TabEdit::Reset { ids: m.ids.clone() });
    }
    if item("Hammer-on / pull-off from previous").check(false).show(ui) {
        send(ui, TabEdit::Legato { ids: m.ids.clone() });
    }
    if m.ids.len() == 1 && (!m.valid_links.is_empty() || m.link.is_some()) {
        separator(ui);
        for &kind in &m.valid_links {
            if item(link_name(kind)).check(m.link == Some(kind)).show(ui) {
                send(ui, TabEdit::SetLink { id: m.note, kind: Some(kind) });
            }
        }
        if m.link.is_some_and(|k| k != LinkType::Dashed) && item("Remove link").check(false).show(ui) {
            send(ui, TabEdit::SetLink { id: m.note, kind: None });
        }
    }
    chosen
}
