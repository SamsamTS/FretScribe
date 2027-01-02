use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    #[default]
    MusicXml,
    /// Either of the two Guitar Pro files, see [`GpFormat`].
    #[serde(alias = "Gp5")]
    GuitarPro,
}

/// Which Guitar Pro file the export writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GpFormat {
    Gp5,
    /// Guitar Pro 7 and later.
    #[default]
    Gp,
}

impl Format {
    pub const ALL: [Self; 2] = [Self::MusicXml, Self::GuitarPro];

    /// The file extension; `gp` picks the Guitar Pro file.
    pub fn extension(self, gp: GpFormat) -> &'static str {
        match (self, gp) {
            (Self::MusicXml, _) => "musicxml",
            (Self::GuitarPro, GpFormat::Gp5) => "gp5",
            (Self::GuitarPro, GpFormat::Gp) => "gp",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::MusicXml => "MusicXML",
            Self::GuitarPro => "Guitar Pro",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MusicXmlOptions {
    /// A TAB staff under the notation staff.
    pub tab_staff: bool,
}

/// Everything the export form edits. The notation fields feed the staff layout; the view's own values are never read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportOptions {
    pub title: String,
    pub artist: String,
    pub guitar_8vb: bool,
    pub strict_beats: bool,
    /// Consecutive measures with tempos within this percentage of the first one share their rounded average.
    pub tempo_tolerance_pct: f64,
    /// Leave out the empty measures after the last note.
    pub trim_trailing: bool,
    /// Write every repeat out as measures instead of repeat bars and endings.
    pub expand_repeats: bool,
    /// The fewest written bars worth a repeat.
    pub min_repeat_bars: usize,
    /// The highest pass an ending may name, 1 to 8 (1: no endings). Repeats without endings are not limited.
    pub max_endings: usize,
    pub musicxml: MusicXmlOptions,
    pub gp_format: GpFormat,
    /// Chord names above the staff (Guitar Pro).
    pub chords: bool,
    /// Where each chord starts (seconds on the project's timeline) and its name; filled in for the export.
    #[serde(skip)]
    pub chord_names: Vec<(f64, String)>,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            title: String::new(),
            artist: String::new(),
            guitar_8vb: true,
            strict_beats: true,
            tempo_tolerance_pct: 10.0,
            trim_trailing: true,
            expand_repeats: false,
            min_repeat_bars: 1,
            max_endings: 8,
            musicxml: MusicXmlOptions::default(),
            gp_format: GpFormat::default(),
            chords: false,
            chord_names: Vec::new(),
        }
    }
}
