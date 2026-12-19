//! The import choices: one panel shared by the dialog of an open project and the new-project form. The file is read
//! once; every change of the choices re-runs the import for the preview.

use std::convert::Infallible;

use eframe::egui::{self, Context, Ui};
use fretscribe_core::{Project, TimeSignature, TICKS_PER_BEAT};
use fretscribe_import::{first_free, import, inspect, place, Bars, Format, Import, ImportOptions, Info, Merge};
use fretscribe_ui::kit::{self, Btn, ButtonKind, Modal, Tip};
use fretscribe_ui::theme;

use crate::session::Session;

pub struct ImportPanel {
    pub file_name: String,
    bytes: Vec<u8>,
    format: Format,
    info: Info,
    pub options: ImportOptions,
    pub merge: Merge,
    /// Replacing: the project keeps its tuning and capo.
    pub keep_tuning: bool,
    shown: Option<ImportOptions>,
    pub preview: Result<Import, String>,
}

impl ImportPanel {
    pub fn new(file_name: String, extension: &str, bytes: Vec<u8>) -> Result<Self, String> {
        let format = Format::detect(&bytes, extension).ok_or("This is not a MusicXML or Guitar Pro file")?;
        let info = inspect(&bytes, format).map_err(|e| e.to_string())?;
        let track = info.tracks.iter().position(|t| !t.percussion && t.strings > 0).ok_or("The file has no guitar track")?;
        let options = ImportOptions { track, ..ImportOptions::default() };
        Ok(Self { file_name, bytes, format, info, options, merge: Merge::Replace, keep_tuning: false, shown: None, preview: Err(String::new()) })
    }

    /// The title, else the file name without its extension.
    pub fn name(&self) -> String {
        let stem = self.file_name.rsplit_once('.').map_or(self.file_name.as_str(), |s| s.0);
        [self.info.title.trim(), stem].into_iter().find(|s| !s.is_empty()).unwrap_or("Import").to_owned()
    }

    /// Re-runs the import when the choices or the target changed.
    pub fn refresh(&mut self, onto: Vec<TimeSignature>, tuning: Option<(Vec<u8>, u8)>) {
        (self.options.onto, self.options.tuning) = (onto, tuning);
        if self.shown.as_ref() != Some(&self.options) {
            self.preview = import(&self.bytes, self.format, &self.options).map_err(|e| e.to_string());
            self.shown = Some(self.options.clone());
        }
    }

    /// `existing`: the notes go into an open project, which adds the choice of where.
    pub fn ui(&mut self, ui: &mut Ui, existing: bool) {
        ui.label(egui::RichText::new(&self.file_name).family(theme::mono()));
        let (title, artist) = (&self.info.title, &self.info.artist);
        if !title.is_empty() || !artist.is_empty() {
            ui.label(egui::RichText::new([title.as_str(), artist.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" \u{2013} ")).color(theme::HINT));
        }
        if existing {
            ui.add_space(6.0);
            kit::segmented(
                ui,
                &mut self.merge,
                &[
                    (Merge::Replace, "Replace the notes", None, "All the notes of the project are removed"),
                    (Merge::Append, "Add after the last note", None, "The notes go in the empty measures after the last note; measures are added if needed"),
                ],
            );
            ui.add_enabled_ui(self.merge == Merge::Replace, |ui| {
                let mut file = !self.keep_tuning;
                kit::checkbox(ui, &mut file, "Tuning and capo from the file").tip("Off: the notes are placed on the project's tuning");
                self.keep_tuning = !file;
            });
        }
        if self.info.tracks.len() > 1 {
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Track").color(theme::LABEL));
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (i, t) in self.info.tracks.iter().enumerate() {
                    let capo = if t.capo > 0 { format!(", capo {}", t.capo) } else { String::new() };
                    let detail = if t.percussion { "percussion".to_owned() } else { format!("{} strings{capo}", t.strings) };
                    if kit::item(&t.name).selected(self.options.track == i).shortcut(&detail).enabled(!t.percussion && t.strings > 0).show(ui) {
                        self.options.track = i;
                    }
                }
            });
        }
        ui.add_space(6.0);
        ui.label(egui::RichText::new("Options").color(theme::LABEL));
        let tip = if existing { "Off: the project keeps its tempos. On: measures whose tempo changes are no longer anchored to the audio" } else { "Off: the Base BPM of the form is used" };
        kit::checkbox(ui, &mut self.options.tempo, "Tempo from the file").tip(tip);
        kit::checkbox(ui, &mut self.options.chords, "Chord names").tip("Guitar Pro: the chord names replace the analysed chords");
        ui.label("Bars that do not add up");
        {
            let sig = if existing { "the project's signatures" } else { "the form's time signature" };
            let (overflow, truncate) =
                (format!("Notes follow each other from the start, ignoring the bar lines of {sig}"), format!("Notes are cut at the end of their measure of {sig}, and dropped if they start after it"));
            kit::segmented(
                ui,
                &mut self.options.bars,
                &[
                    (Bars::Change, "Match the file", None, "The measures take the time signatures of the file"),
                    (Bars::Overflow, "Overflow", None, &overflow),
                    (Bars::Truncate, "Truncate", None, &truncate),
                ],
            );
        }
        ui.add_space(6.0);
        match &self.preview {
            Ok(i) => {
                ui.label(format!("{} measures, {} notes", i.project.measures.len(), i.project.notes.len()));
                roll(ui, &i.project);
                for w in &i.warnings {
                    ui.label(egui::RichText::new(w).color(theme::HINT));
                }
            }
            Err(e) => {
                ui.colored_label(theme::ERROR, e);
            }
        }
        ui.label(egui::RichText::new(self.format.losses()).color(theme::HINT));
    }
}

/// The dialog of an open project: Import puts the notes in one undoable edit.
pub fn show(ctx: &Context, s: &mut Session) {
    let Some(mut f) = s.import.take() else { return };
    let p = &s.project;
    let first = if f.merge == Merge::Append { first_free(p) } else { 0 };
    let onto = p.measures.iter().skip(first).map(|m| m.time_sig).collect();
    let keep = f.merge == Merge::Append || f.keep_tuning;
    f.refresh(onto, keep.then(|| (p.tuning.open_strings.clone(), p.capo)));
    const BUTTONS: [Btn; 2] = [Btn::cancel(), Btn::new("Import", "import", ButtonKind::Primary)];
    let enabled = [true, f.preview.is_ok()];
    let (picked, ()) = Modal::new("Import", &BUTTONS).enabled(&enabled).width(460.0).show(ctx, "import", |ui| f.ui(ui, true));
    if picked == Some(0) {
        return;
    }
    if picked != Some(1) || f.preview.is_err() {
        s.import = Some(f);
        return;
    }
    let Ok(imp) = std::mem::replace(&mut f.preview, Err(String::new())) else { return };
    s.edit("Import", |p: &mut Project| {
        place(p, &imp.project, f.merge, f.options.tempo);
        Ok::<_, Infallible>(())
    });
    s.toast_kind(format!("Imported {}", f.file_name), kit::ToastKind::Success);
    if !imp.warnings.is_empty() {
        s.toast_kind(format!("Not imported: {}", imp.warnings.join("; ")), kit::ToastKind::Warning);
    }
}

/// The notes over the whole piece, pitch up, one tick per column.
fn roll(ui: &mut Ui, p: &Project) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(420.0, 90.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 3.0, theme::PANEL_BG);
    let ticks = |sig: TimeSignature| i64::from(sig.numerator) * 4 * TICKS_PER_BEAT / i64::from(sig.denominator);
    let mut at = std::collections::HashMap::new();
    let total = p.measures.iter().fold(0, |t, m| {
        at.insert(m.id, t);
        t + ticks(m.time_sig)
    });
    let Some((lo, hi)) = p.notes.iter().map(|n| n.midi).fold(None, |r: Option<(u8, u8)>, m| Some(r.map_or((m, m), |(a, b)| (a.min(m), b.max(m))))) else { return };
    let x = |t: i64| rect.left() + rect.width() * t as f32 / total.max(1) as f32;
    let row = rect.height() / f32::from(hi - lo + 1).max(8.0);
    for n in &p.notes {
        let (Some(s), Some(e)) = (at.get(&n.start.measure), at.get(&n.end.measure)) else { continue };
        let y = rect.bottom() - row * f32::from(n.midi - lo + 1);
        let r = egui::Rect::from_min_max(egui::pos2(x(s + n.start.tick), y), egui::pos2(x(e + n.end.tick).max(x(s + n.start.tick) + 1.0), y + row.max(1.5)));
        ui.painter().rect_filled(r, 0.0, theme::accent());
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/app/import_form.rs"]
mod tests;
