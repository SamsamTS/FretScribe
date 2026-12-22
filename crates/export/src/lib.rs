//! Export of the guitar transcription to MusicXML and Guitar Pro (5 and 7+), all written from one [`Score`](score::Score).

mod gp5;
mod gpif;
mod musicxml;
mod options;
mod score;

pub use options::{ExportOptions, Format, GpFormat, MusicXmlOptions};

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
    let score = score::build(project, options, true);
    let mut warnings = score.warnings.clone();
    score::count(&mut warnings, score.unplaced, "Notes without a string/fret were written without tab numbers");
    Export { bytes: musicxml::write(&score, options).into_bytes(), warnings }
}

pub const HOMEPAGE: &str = "https://github.com/SamsamTS/FretScribe";

/// The Guitar Pro file `options.gp_format` names.
pub fn export_guitar_pro(project: &fretscribe_core::Project, options: &ExportOptions) -> Result<Export, ExportError> {
    write_gp(project, options, options.gp_format)
}

/// A Guitar Pro 5 file (.gp5).
pub fn export_gp5(project: &fretscribe_core::Project, options: &ExportOptions) -> Result<Export, ExportError> {
    write_gp(project, options, GpFormat::Gp5)
}

/// A Guitar Pro 7+ file (.gp).
pub fn export_gp(project: &fretscribe_core::Project, options: &ExportOptions) -> Result<Export, ExportError> {
    write_gp(project, options, GpFormat::Gp)
}

fn write_gp(project: &fretscribe_core::Project, options: &ExportOptions, format: GpFormat) -> Result<Export, ExportError> {
    let gp5 = format == GpFormat::Gp5;
    let mut score = score::build(project, options, !gp5);
    if gp5 {
        score.single_dots();
    }
    let (bytes, mut extra) = if gp5 { gp5::write(&score)? } else { (gpif::write(&score)?, Vec::new()) };
    let mut warnings = score.warnings.clone();
    score::count(&mut warnings, score.unplaced, "Notes without a string/fret were left out of the Guitar Pro file");
    if gp5 {
        score::count(&mut warnings, score.ghosts(false), "Ghost grace notes were written as plain notes in the Guitar Pro 5 file");
    }
    if !gp5 {
        score::count(&mut warnings, score.slide_marks(), "Slide in/out marks were left out of the Guitar Pro 7 file");
        score::count(&mut warnings, score.slaps(), "Tap, slap and pop notes were left out of the Guitar Pro 7 file");
    }
    warnings.append(&mut extra);
    Ok(Export { bytes, warnings })
}

/// Losses known without building: what the form shows before the export.
pub fn known_losses(project: &fretscribe_core::Project) -> Vec<String> {
    score::reference_warning(project).into_iter().collect()
}
