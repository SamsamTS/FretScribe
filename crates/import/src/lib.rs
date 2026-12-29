//! Import of MusicXML and Guitar Pro 3-5 files into a new project without audio, through one intermediate `Score`.

mod gp;
mod gpif;
mod musicxml;
mod place;
mod score;

use fretscribe_core::{Project, TimeSignature};
use serde::{Deserialize, Serialize};

pub use place::{first_free, place, Merge};

/// Files bigger than this are refused before any parsing.
pub const MAX_BYTES: usize = 64 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    MusicXml,
    /// Guitar Pro 3, 4, 5 and 7 (`.gp`).
    Gp,
}

impl Format {
    /// From the content first, the extension second.
    pub fn detect(bytes: &[u8], extension: &str) -> Option<Self> {
        let head = bytes.get(..bytes.len().min(512)).unwrap_or_default();
        let text = String::from_utf8_lossy(head);
        let text = text.trim_start_matches('\u{feff}').trim_start();
        if bytes.get(1..20) == Some(b"FICHIER GUITAR PRO ") {
            return Some(Self::Gp);
        }
        if gpif::is_gp(bytes) {
            return Some(Self::Gp);
        }
        if text.starts_with("<?xml") || text.starts_with("<score-") || text.starts_with("<!DOCTYPE score") || bytes.starts_with(b"PK") {
            return Some(Self::MusicXml);
        }
        match extension.to_ascii_lowercase().as_str() {
            "gp3" | "gp4" | "gp5" | "gp" => Some(Self::Gp),
            "musicxml" | "xml" | "mxl" => Some(Self::MusicXml),
            _ => None,
        }
    }

    /// What this format is known to lose, for the form's notes line.
    pub fn losses(self) -> &'static str {
        match self {
            Self::MusicXml => "Repeats and endings become repeats (nested ones, jumps and D.C. are not followed). Lyrics, dynamics, chords and fingerings are ignored.",
            Self::Gp => "Repeats and endings become repeats (nested ones are not followed). Chord diagrams, text, rhythm feel and everything but the notes' techniques are ignored.",
        }
    }
}

/// Text for the person: what is wrong with the file.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ImportError(pub String);

#[derive(Clone, Debug, PartialEq)]
pub struct TrackInfo {
    pub name: String,
    pub strings: usize,
    /// Open strings, lowest first.
    pub tuning: Vec<u8>,
    pub capo: u8,
    pub percussion: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Info {
    pub title: String,
    pub artist: String,
    pub tracks: Vec<TrackInfo>,
}

/// What to do with a bar whose notes do not add up to its time signature.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Bars {
    /// The bar takes the signature its content has.
    #[default]
    Change,
    /// Notes follow each other from the start; bar lines are laid over them.
    Overflow,
    /// Notes are cut at the end of their bar, and dropped when they start after it.
    Truncate,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImportOptions {
    pub track: usize,
    /// Off: every measure gets `fixed_bpm`.
    pub tempo: bool,
    pub fixed_bpm: f64,
    pub bars: Bars,
    /// Keep the file's chord names (Guitar Pro only).
    pub chords: bool,
    /// The signatures of the measures the notes go onto (an existing project): with `Overflow` and `Truncate` they stand in for the file's.
    pub onto: Vec<TimeSignature>,
    /// Open strings (lowest first) and capo of a project to place the notes on; the file's own placement is dropped when they differ.
    pub tuning: Option<(Vec<u8>, u8)>,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self { track: 0, tempo: true, fixed_bpm: 120.0, bars: Bars::Change, chords: true, onto: Vec::new(), tuning: None }
    }
}

#[derive(Clone, Debug)]
pub struct Import {
    pub project: Project,
    /// One entry per kind of loss, with its count.
    pub warnings: Vec<String>,
}

fn checked(bytes: &[u8]) -> Result<(), ImportError> {
    if bytes.len() > MAX_BYTES {
        return Err(ImportError("The file is too big".into()));
    }
    Ok(())
}

fn invalid(e: impl ToString) -> ImportError {
    ImportError(e.to_string())
}

/// The XML of a score file (GPIF, MusicXML): DTDs and a BOM are accepted, the node count is bounded.
fn parse_xml(text: &str) -> Result<roxmltree::Document<'_>, ImportError> {
    let options = roxmltree::ParsingOptions { allow_dtd: true, nodes_limit: 5_000_000, entity_resolver: None };
    roxmltree::Document::parse_with_options(text.trim_start_matches('\u{feff}'), options).map_err(invalid)
}

pub fn inspect(bytes: &[u8], format: Format) -> Result<Info, ImportError> {
    checked(bytes)?;
    match format {
        Format::MusicXml => musicxml::inspect(bytes),
        Format::Gp if gpif::is_gp(bytes) => gpif::inspect(bytes),
        Format::Gp => gp::inspect(bytes),
    }
}

pub fn import(bytes: &[u8], format: Format, options: &ImportOptions) -> Result<Import, ImportError> {
    checked(bytes)?;
    let score = match format {
        Format::MusicXml => musicxml::read(bytes, options.track)?,
        Format::Gp if gpif::is_gp(bytes) => gpif::read(bytes, options.track)?,
        Format::Gp => gp::read(bytes, options.track)?,
    };
    score.build(options)
}
