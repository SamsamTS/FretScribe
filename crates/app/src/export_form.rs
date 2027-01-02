//! The export form of a tab: the choices live in the session, so a hidden tab keeps its own half-filled form.

use std::path::Path;

use eframe::egui::{self, Context};
use fretscribe_export::{export_guitar_pro, export_musicxml, known_losses, Export, ExportOptions, Format, GpFormat};
use fretscribe_ui::kit::{self, Btn, ButtonKind, Modal};
use fretscribe_ui::theme;

use crate::session::Session;

#[derive(Clone, Debug)]
pub struct ExportForm {
    pub format: Format,
    pub options: ExportOptions,
    /// Export… was pressed: the shell asks for the file.
    pub confirmed: bool,
}

impl ExportForm {
    /// Format and format options come from the settings; the notation choices start from the view, the title from the project's name.
    pub fn new(s: &Session) -> Self {
        let p = s.prefs();
        let options = ExportOptions {
            title: s.name(),
            guitar_8vb: s.ui.guitar_8vb,
            strict_beats: s.ui.strict_beats,
            musicxml: p.export_musicxml.clone(),
            gp_format: p.export_gp_format,
            tempo_tolerance_pct: p.export_tempo_tolerance_pct,
            trim_trailing: p.export_trim_trailing,
            chords: p.export_chords,
            min_repeat_bars: p.export_min_repeat_bars,
            max_endings: p.export_max_endings,
            ..ExportOptions::default()
        };
        Self { format: p.export_format, options, confirmed: false }
    }

    /// A file name for the save dialog: the title (or "export") without characters a file name cannot hold.
    pub fn file_name(&self) -> String {
        let stem: String = self.options.title.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
        let stem = stem.trim();
        format!("{}.{}", if stem.is_empty() { "export" } else { stem }, self.format.extension(self.options.gp_format))
    }
}

/// A grid row with a labelled count; double-click resets it.
fn number(ui: &mut egui::Ui, label: &str, value: &mut usize, range: std::ops::RangeInclusive<usize>, default: usize) {
    ui.label(label);
    let r = ui.add(egui::DragValue::new(value).range(range).speed(0.1));
    kit::reset_on_double_click(ui, &r, value, default);
    ui.end_row();
}

/// Contents centred on a line of the height of the segmented buttons.
fn row<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) {
    let size = egui::vec2(ui.available_width(), 32.0);
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_size(size);
        add(ui);
    });
}

fn icon(format: Format) -> &'static str {
    match format {
        Format::MusicXml => "export-musicxml",
        Format::GuitarPro => "export-gp",
    }
}

pub fn show(ctx: &Context, s: &mut Session) {
    let Some(mut f) = s.export.take() else { return };
    let losses = known_losses(&s.project);
    const BUTTONS: [Btn; 2] = [Btn::cancel(), Btn::new("Export\u{2026}", "export", ButtonKind::Primary)];
    let (picked, ()) = Modal::new("Export", &BUTTONS).width(560.0).show(ctx, "export", |ui| {
        let formats: Vec<kit::Segment<Format>> = Format::ALL.iter().map(|&f| (f, f.label(), Some(icon(f)), "")).collect();
        kit::segmented(ui, &mut f.format, &formats);
        for (label, text) in [("Title", &mut f.options.title), ("Artist", &mut f.options.artist)] {
            ui.horizontal(|ui| {
                ui.add_sized([52.0, 0.0], egui::Label::new(egui::RichText::new(label).color(theme::HINT)));
                kit::input(ui, text, ui.available_width());
            });
        }
        ui.columns(2, |columns| {
            let [left, right] = columns else { return };
            // As tall as the checkbox that titles the other column.
            left.horizontal(|ui| {
                ui.set_min_height(22.0);
                ui.label(egui::RichText::new("Notation").color(theme::LABEL));
            });
            kit::checkbox(left, &mut f.options.guitar_8vb, "Guitar 8vb");
            kit::checkbox(left, &mut f.options.strict_beats, "Strict beats");
            kit::checkbox(left, &mut f.options.trim_trailing, "Skip empty measures at the end");
            egui::Grid::new("tempo").show(left, |ui| {
                ui.label("Same tempo within");
                let r = ui.add(egui::DragValue::new(&mut f.options.tempo_tolerance_pct).range(0.0..=50.0).speed(0.2).suffix(" %"));
                kit::reset_on_double_click(ui, &r, &mut f.options.tempo_tolerance_pct, ExportOptions::default().tempo_tolerance_pct);
            });
            // Unticked, every repeat is written out as measures.
            let mut repeats = !f.options.expand_repeats;
            kit::checkbox(right, &mut repeats, "Repeats");
            f.options.expand_repeats = !repeats;
            right.add_enabled_ui(repeats, |ui| {
                let default = ExportOptions::default();
                egui::Grid::new("repeat_limits").show(ui, |ui| {
                    number(ui, "Minimum bars", &mut f.options.min_repeat_bars, 1..=64, default.min_repeat_bars);
                    number(ui, "Maximum endings", &mut f.options.max_endings, 1..=8, default.max_endings);
                });
            });
        });
        kit::dialog_rule(ui);
        // One row for either format, so the buttons do not move; its columns are those above.
        ui.columns(2, |columns| {
            let [left, right] = columns else { return };
            match f.format {
                Format::MusicXml => row(left, |ui| {
                    kit::checkbox(ui, &mut f.options.musicxml.tab_staff, "TAB staff under the notation");
                }),
                Format::GuitarPro => {
                    kit::segmented(left, &mut f.options.gp_format, &[(GpFormat::Gp5, "GP5 (.gp5)", None, ""), (GpFormat::Gp, "GP (.gp)", None, "Guitar Pro 7 and later")]);
                    row(right, |ui| {
                        kit::checkbox(ui, &mut f.options.chords, "Chord names above the staff");
                    });
                }
            }
        });
        for loss in &losses {
            ui.label(egui::RichText::new(loss).color(theme::HINT));
        }
    });
    if picked == Some(0) {
        return;
    }
    f.confirmed = picked == Some(1);
    s.export = Some(f);
}

/// Builds the file for `format`; the error is text for a toast.
pub fn build(s: &Session, format: Format, options: &ExportOptions) -> Result<Export, String> {
    match format {
        Format::MusicXml => Ok(export_musicxml(&s.project, options)),
        Format::GuitarPro => {
            let mut options = options.clone();
            options.chord_names = s.chord_names();
            export_guitar_pro(&s.project, &options).map_err(|e| e.to_string())
        }
    }
}

/// Exports the open form to `path`. On success the form closes and the choices that are remembered go to the settings;
/// on failure it stays open with the error in a toast. Neither touches the project, the view or the undo history.
pub fn export_to(s: &mut Session, path: &Path) {
    let Some(form) = s.export.take() else { return };
    let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
    let result = build(s, form.format, &form.options).and_then(|e| fretscribe_core::write_atomic(path, &e.bytes).map(|()| e).map_err(|e| e.to_string()));
    match result {
        Ok(export) => {
            {
                let mut prefs = s.prefs_mut();
                prefs.export_format = form.format;
                prefs.export_tempo_tolerance_pct = form.options.tempo_tolerance_pct;
                prefs.export_trim_trailing = form.options.trim_trailing;
                prefs.export_chords = form.options.chords;
                prefs.export_min_repeat_bars = form.options.min_repeat_bars;
                prefs.export_max_endings = form.options.max_endings;
                prefs.export_gp_format = form.options.gp_format;
                prefs.export_musicxml = form.options.musicxml.clone();
            }
            s.toast_kind(format!("Exported {name}"), kit::ToastKind::Success);
            if !export.warnings.is_empty() {
                s.toast_kind(format!("Not exported: {}", export.warnings.join("; ")), kit::ToastKind::Warning);
            }
        }
        Err(e) => {
            s.toast(format!("Export failed: {e}"), true);
            s.export = Some(ExportForm { confirmed: false, ..form });
        }
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/app/export_form.rs"]
mod tests;
