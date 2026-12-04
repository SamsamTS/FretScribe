//! The export form of a tab: the choices live in the session, so a hidden tab keeps its own half-filled form.

use std::path::Path;

use eframe::egui::{self, Context, Key, Modifiers};
use fretscribe_export::{export_gp5, export_gp7, export_musicxml, known_losses, Export, ExportOptions, Format};
use fretscribe_ui::{kit, theme};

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
        let options = ExportOptions { title: s.name(), guitar_8vb: s.ui.guitar_8vb, strict_beats: s.ui.strict_beats, musicxml: p.export_musicxml.clone(), tempo_tolerance_pct: p.export_tempo_tolerance_pct, trim_trailing: p.export_trim_trailing, ..ExportOptions::default() };
        Self { format: p.export_format, options, confirmed: false }
    }

    /// A file name for the save dialog: the title (or "export") without characters a file name cannot hold.
    pub fn file_name(&self) -> String {
        let stem: String = self.options.title.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '_' } else { c }).collect();
        let stem = stem.trim();
        format!("{}.{}", if stem.is_empty() { "export" } else { stem }, self.format.extension())
    }
}

fn icon(format: Format) -> &'static str {
    match format {
        Format::MusicXml => "export-musicxml",
        Format::Gp5 | Format::Gp7 => "export-gp",
    }
}

pub fn show(ctx: &Context, s: &mut Session) {
    let Some(mut f) = s.export.take() else { return };
    let losses = known_losses(&s.project);
    let (mut open, mut cancel, mut confirm) = (true, false, false);
    theme::dialog(ctx, "Export").open(&mut open).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
        ui.horizontal(|ui| {
            for format in Format::ALL {
                let image = egui::Image::new(kit::icon(icon(format))).fit_to_exact_size(egui::vec2(18.0, 18.0));
                if ui.add(egui::Button::image_and_text(image, format.label()).selected(f.format == format)).clicked() {
                    f.format = format;
                }
            }
        });
        ui.add_space(6.0);
        egui::Grid::new("export_info").num_columns(2).show(ui, |ui| {
            ui.label("Title");
            ui.text_edit_singleline(&mut f.options.title);
            ui.end_row();
            ui.label("Artist");
            ui.text_edit_singleline(&mut f.options.artist);
            ui.end_row();
        });
        ui.add_space(6.0);
        ui.label(egui::RichText::new("Notation").color(theme::LABEL));
        ui.checkbox(&mut f.options.guitar_8vb, "Guitar 8vb");
        ui.checkbox(&mut f.options.strict_beats, "Strict beats");
        ui.checkbox(&mut f.options.trim_trailing, "Skip empty measures at the end");
        ui.horizontal(|ui| {
            ui.label("Same tempo within");
            ui.add(egui::DragValue::new(&mut f.options.tempo_tolerance_pct).range(0.0..=50.0).speed(0.2).suffix(" %"));
        });
        if f.format == Format::MusicXml {
            ui.add_space(6.0);
            ui.label(egui::RichText::new("MusicXML").color(theme::LABEL));
            ui.checkbox(&mut f.options.musicxml.tab_staff, "TAB staff under the notation");
        }
        for loss in &losses {
            ui.add_space(4.0);
            ui.label(egui::RichText::new(loss).color(theme::HINT));
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            confirm = ui.button("Export…").clicked();
            cancel = ui.button("Cancel").clicked();
        });
    });
    let typing = kit::typing(ctx);
    let enter = !typing && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
    if cancel || !open || ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        return;
    }
    f.confirmed = confirm || enter;
    s.export = Some(f);
}

/// Builds the file for `format`; the error is text for a toast.
pub fn build(s: &Session, format: Format, options: &ExportOptions) -> Result<Export, String> {
    match format {
        Format::MusicXml => Ok(export_musicxml(&s.project, options)),
        Format::Gp5 => export_gp5(&s.project, options).map_err(|e| e.to_string()),
        Format::Gp7 => export_gp7(&s.project, options).map_err(|e| e.to_string()),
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
                prefs.export_musicxml = form.options.musicxml.clone();
            }
            s.toast(format!("Exported {name}"), false);
            if !export.warnings.is_empty() {
                s.toast(format!("Not exported: {}", export.warnings.join("; ")), false);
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
