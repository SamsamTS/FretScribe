//! Export of the guitar transcription to MusicXML and Guitar Pro 5, both written from one [`Score`](score::Score).

mod gp5;
mod musicxml;
mod options;
mod score;

pub use options::{ExportOptions, Format, MusicXmlOptions};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Export {
    pub bytes: Vec<u8>,
    /// One entry per kind of loss, with its count.
    pub warnings: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("{0}")]
    Write(String),
}

pub fn export_musicxml(project: &fretscribe_core::Project, options: &ExportOptions) -> Export {
    let score = score::build(project, options);
    let mut warnings = score.warnings.clone();
    score::count(&mut warnings, score.unplaced, "Notes without a string/fret were written without tab numbers");
    Export { bytes: musicxml::write(&score, options).into_bytes(), warnings }
}

pub const HOMEPAGE: &str = "https://github.com/SamsamTS/FretScribe";

pub fn export_gp5(project: &fretscribe_core::Project, options: &ExportOptions) -> Result<Export, ExportError> {
    export_gp(project, options, false)
}

/// Guitar Pro 7 and later (.gp).
pub fn export_gp7(project: &fretscribe_core::Project, options: &ExportOptions) -> Result<Export, ExportError> {
    export_gp(project, options, true)
}

fn export_gp(project: &fretscribe_core::Project, options: &ExportOptions, modern: bool) -> Result<Export, ExportError> {
    let mut score = score::build(project, options);
    if !modern {
        score.single_dots();
    }
    let (bytes, mut extra) = gp5::write(&score, modern)?;
    let mut warnings = score.warnings.clone();
    score::count(&mut warnings, score.unplaced, "Notes without a string/fret were left out of the Guitar Pro file");
    warnings.append(&mut extra);
    Ok(Export { bytes, warnings })
}

/// Losses known without building: what the form shows before the export.
pub fn known_losses(project: &fretscribe_core::Project) -> Vec<String> {
    score::reference_warning(project).into_iter().collect()
}
