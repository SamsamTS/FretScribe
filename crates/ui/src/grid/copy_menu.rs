//! The header's copy button and its popup.

use egui::{Id, Rect, Ui};
use fretscribe_core::repeat;

use super::header::{chip, paint_icon, CONTROL};
use super::{GridEvent, GridOverlay};
use crate::kit;

const WIDTH: f32 = 230.0;

#[derive(Clone, Default)]
struct Form {
    list: String,
    times: usize,
    span: usize,
}

/// A `label  - n +` row.
fn stepper(ui: &mut Ui, label: &str, n: &mut usize, max: usize) {
    ui.horizontal(|ui| {
        ui.label(label);
        for (icon, next, tip) in [("minus", n.saturating_sub(1), "Fewer"), ("plus", *n + 1, "More")] {
            ui.add_enabled_ui((1..=max).contains(&next), |ui| {
                if kit::ibtn_sized(ui, icon, tip, false, CONTROL, 16.0).clicked() {
                    *n = next;
                }
            });
            if icon == "minus" {
                ui.label(n.to_string());
            }
        }
    });
}

impl GridOverlay<'_> {
    /// `selection` fills the list when the popup opens.
    pub(super) fn copy_item(&self, ui: &mut Ui, id: Id, rect: Rect, (index, number, ignored): (usize, usize, usize), selection: &str, events: &mut Vec<GridEvent>) {
        let popup = id.with("copy");
        let r = chip(ui, rect, id, true, false, "Copy measures here, expand or clear copies");
        paint_icon(ui, "copy", rect.center(), 16.0, true);
        if r.clicked() {
            kit::toggle(ui.ctx(), popup);
            ui.data_mut(|d| d.insert_temp(popup, Form { list: selection.to_owned(), times: 1, span: 1 }));
        }
        let measures = self.tempo.measures();
        let copy = measures[index].repeat_of.is_some();
        kit::popover(ui, popup, &r, false, &format!("Measure {number}{}", if copy { " (copy)" } else { "" }), WIDTH, |ui| {
            let mut form: Form = ui.data(|d| d.get_temp(popup)).unwrap_or_default();
            let from = repeat::parse_measures(measures, ignored, &form.list);
            // Read before the text field sees the keys.
            let entered = ui.input(|i| i.key_pressed(egui::Key::Enter));
            let opts = kit::FieldOpts {
                width: WIDTH - 24.0,
                height: CONTROL,
                invalid: !form.list.is_empty() && from.is_none(),
                left: 10,
                right: 10,
                commit: &|_| None,
                tip: "Measures to copy, as 10-15 or 1-2, 4",
                placeholder: "Measures, e.g. 10-15",
            };
            kit::text_field(ui, opts, |_| {}, &mut form.list, |_| {});
            stepper(ui, "Times", &mut form.times, 99);
            let clicked = kit::item("Copy here").enabled(from.is_some()).show(ui);
            let mut event = from.filter(|_| clicked || entered).map(|from| GridEvent::CopyMeasures { at: index, from, times: form.times });
            if copy || repeat::copy_count(measures, index) > 0 {
                kit::separator(ui);
                if copy {
                    stepper(ui, "Measures from here", &mut form.span, measures.len() - index);
                    if kit::item("Expand into notes").show(ui) {
                        event = Some(GridEvent::ExpandCopies { index, count: form.span });
                    }
                }
                if kit::item("Clear").danger().show(ui) {
                    event = Some(GridEvent::ClearMeasures { index, count: form.span });
                }
            }
            ui.data_mut(|d| {
                d.insert_temp(popup, form);
                d.remove::<bool>(kit::uid(kit::KEY_USED));
            });
            if let Some(event) = event {
                events.push(event);
                kit::close(ui.ctx(), popup);
                // The app's own Enter shortcut must not see this one.
                ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
            }
        });
    }
}
