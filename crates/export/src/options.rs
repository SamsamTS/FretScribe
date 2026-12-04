use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    #[default]
    MusicXml,
    Gp5,
    Gp7,
}

impl Format {
    pub const ALL: [Self; 3] = [Self::MusicXml, Self::Gp5, Self::Gp7];

    pub fn extension(self) -> &'static str {
        match self {
            Self::MusicXml => "musicxml",
            Self::Gp5 => "gp5",
            Self::Gp7 => "gp",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::MusicXml => "MusicXML",
            Self::Gp5 => "Guitar Pro 5",
            Self::Gp7 => "Guitar Pro 7+",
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
    pub musicxml: MusicXmlOptions,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self { title: String::new(), artist: String::new(), guitar_8vb: true, strict_beats: true, tempo_tolerance_pct: 10.0, trim_trailing: true, musicxml: MusicXmlOptions::default() }
    }
}
