//! The header's `||:`, `:||` and alternate-endings buttons and their popups.

use egui::{Align2, Id, Rect, Ui};
use fretscribe_core::repeat::{self, Side, MAX_PLAYS};

use super::header::{chip, paint_icon, Item, RepeatButtons, CONTROL, GAP};
use super::{GridEvent, GridOverlay};
use crate::{kit, theme};

fn end_event(index: usize, plays: Option<u8>) -> GridEvent {
    GridEvent::RepeatEndChanged { index, plays, overlap: None }
}

/// The count after `delta` notches, when it changes.
pub(super) fn stepped(plays: u8, delta: i32) -> Option<u8> {
    let next = (i32::from(plays) + delta).clamp(2, i32::from(MAX_PLAYS)) as u8;
    (next != plays).then_some(next)
}

impl GridOverlay<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn repeat_item(&self, ui: &mut Ui, id: Id, rect: Rect, item: Item, b: &RepeatButtons, index: usize, events: &mut Vec<GridEvent>) {
        let (icon, lit, label, tip) = match item {
            Item::RepeatStart => {
                let on = b.start == Some(true);
                ("repeat-start", on, String::new(), if on { "Remove this repeat" } else { "Start a repeat here" })
            }
            Item::RepeatEnd => {
                let plays = b.end.flatten();
                let label = plays.map_or_else(String::new, |n| format!("\u{d7}{n}"));
                ("repeat-end", plays.is_some(), label, if plays.is_some() { "Repeat count and removal (wheel: count)" } else { "End the repeat here (\u{d7}2)" })
            }
            _ => {
                let label = b.ending.clone().unwrap_or_default();
                ("alt-ending", !label.is_empty(), label, "Alternate endings: choose which repeats play this measure")
            }
        };
        let popup = id.with("repeat");
        let r = chip(ui, rect, id, self.editable, lit, tip);
        let icon_at = if label.is_empty() { rect.center() } else { egui::pos2(rect.left() + CONTROL / 2.0, rect.center().y) };
        paint_icon(ui, icon, icon_at, 16.0, self.editable);
        if !label.is_empty() {
            ui.painter().text(egui::pos2(rect.right() - GAP * 1.5, rect.center().y), Align2::RIGHT_CENTER, label, kit::medium13(), theme::TEXT);
        }
        if !self.editable {
            return;
        }
        match item {
            Item::RepeatStart if r.clicked() => events.push(GridEvent::RepeatStartToggled { index, on: !lit }),
            Item::RepeatEnd => match b.end.flatten() {
                None if r.clicked() => events.push(end_event(index, Some(2))),
                None => {}
                Some(plays) => {
                    if r.clicked() {
                        kit::toggle(ui.ctx(), popup);
                    }
                    if let Some(n) = stepped(plays, kit::wheel(ui, &r)) {
                        events.push(end_event(index, Some(n)));
                    }
                    self.count_popup(ui, popup, &r, index, plays, events);
                }
            },
            Item::Endings => {
                if r.clicked() {
                    kit::toggle(ui.ctx(), popup);
                    ui.data_mut(|d| d.insert_temp(popup, false));
                }
                self.endings_popup(ui, popup, &r, index, events);
            }
            _ => {}
        }
    }

    fn count_popup(&self, ui: &mut Ui, popup: Id, button: &egui::Response, index: usize, plays: u8, events: &mut Vec<GridEvent>) {
        let title = format!("Repeat \u{b7} ends at measure {}", self.number(index));
        kit::popover(ui, popup, button, false, &title, 190.0, |ui| {
            ui.horizontal(|ui| {
                ui.label("Play");
                for (icon, delta, tip) in [("minus", -1, "Fewer"), ("plus", 1, "More")] {
                    let next = stepped(plays, delta);
                    ui.add_enabled_ui(next.is_some(), |ui| {
                        if kit::ibtn_sized(ui, icon, tip, false, CONTROL, 16.0).clicked() {
                            events.extend(next.map(|n| end_event(index, Some(n))));
                        }
                    });
                    if delta < 0 {
                        ui.label(format!("\u{d7}{plays}"));
                    }
                }
            });
            kit::separator(ui);
            if kit::item("Remove repeat").danger().show(ui) {
                events.push(end_event(index, None));
                kit::close(ui.ctx(), popup);
            }
        });
    }

    fn number(&self, index: usize) -> usize {
        repeat::display_number(self.tempo.measures(), self.header.as_ref().map_or(0, |h| h.ignored), index)
    }

    /// Rows are the section's measures, columns its passes; `popup`'s memory says whether all rows show.
    fn endings_popup(&self, ui: &mut Ui, popup: Id, button: &egui::Response, index: usize, events: &mut Vec<GridEvent>) {
        let measures = self.tempo.measures();
        let Some(s) = repeat::section_of(measures, index) else { return };
        let title = format!("Alternate endings \u{b7} measure {}", self.number(index));
        let width = 70.0 + 24.0 * f32::from(s.plays.min(8));
        kit::popover(ui, popup, button, false, &title, width.max(210.0), |ui| {
            let (mut members, sets) = (repeat::members(measures, &s), repeat::passes(measures));
            members.sort_by_key(|&row| self.number(row));
            let current = repeat::source(measures, index);
            let all: bool = ui.data(|d| d.get_temp(popup)).unwrap_or(false);
            egui::ScrollArea::both().max_height(220.0).show(ui, |ui| {
                egui::Grid::new(popup.with("matrix")).striped(false).spacing([4.0, 2.0]).show(ui, |ui| {
                    kit::hint(ui, "Measure");
                    for pass in 1..=s.plays {
                        kit::hint(ui, &pass.to_string());
                    }
                    ui.end_row();
                    for &row in members.iter().filter(|&&row| all || row == current) {
                        let text = egui::RichText::new(format!("m{}", self.number(row)));
                        ui.label(if row == current { text.color(theme::accent()) } else { text });
                        // The occurrence clicked from, or the source for the other rows.
                        let at = if row == current { index } else { row };
                        for pass in 1..=s.plays {
                            let mut on = sets[row].contains(&pass);
                            let alone = on && measures[s.start..=s.end].iter().filter(|m| m.repeat_pass == pass).count() == 1;
                            let enabled = !on || (sets[row].len() > 1 && !alone);
                            let r = ui.add_enabled_ui(enabled, |ui| kit::checkbox(ui, &mut on, "")).inner;
                            if r.on_disabled_hover_text("A measure plays at least once, and no repeat is left empty").changed() {
                                events.push(GridEvent::PassToggled { index: at, pass, on });
                            }
                        }
                        ui.end_row();
                    }
                });
            });
            let several = members.len() > 1;
            if several {
                let label = if all { "Show this measure only".to_owned() } else { format!("Show all {} measures", members.len()) };
                if kit::item(&label).show(ui) {
                    ui.data_mut(|d| d.insert_temp(popup, !all));
                }
            }
            kit::hint(ui, &format!("A new ending plays only in the repeat you opened this from ({}).", measures[index].repeat_pass));
            kit::separator(ui);
            for (label, side) in [("Add ending before", Side::Before), ("Add ending after", Side::After)] {
                if kit::item(label).show(ui) {
                    events.push(GridEvent::EndingAdded { index, side });
                }
            }
            let remove = kit::item("Remove this ending").danger().enabled(several).show_response(ui);
            if remove.1 {
                events.push(GridEvent::EndingRemoved { index });
                kit::close(ui.ctx(), popup);
            }
            if !several {
                remove.0.on_hover_text("A repeat keeps at least one measure");
            }
        });
    }
}
