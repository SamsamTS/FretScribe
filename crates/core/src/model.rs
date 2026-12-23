use std::collections::HashSet;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::harmony::Harmony;
use crate::measures::generate_measures;
use crate::pitch::PitchRef;
use crate::wire::{default_reference_hz, is_default, is_default_reference_hz, lenient, lenient_reference_hz, lenient_role};

pub const MIN_BPM: f64 = 10.0;
pub const MAX_BPM: f64 = 500.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TimeSignature {
    pub numerator: u8,
    pub denominator: u8,
}

impl TimeSignature {
    pub const COMMON: Self = Self::new(4, 4);

    pub const fn new(numerator: u8, denominator: u8) -> Self {
        Self { numerator, denominator }
    }

    /// Denominator beats in one main beat: 3 in compound meters (6/8, 9/8, 12/8), else 1.
    pub fn beat_group(self) -> u8 {
        if self.denominator >= 8 && self.numerator > 3 && self.numerator.is_multiple_of(3) {
            3
        } else {
            1
        }
    }

    pub fn is_valid(self) -> bool {
        (1..=64).contains(&self.numerator) && matches!(self.denominator, 1 | 2 | 4 | 8 | 16 | 32 | 64)
    }

    pub fn beats(self) -> f64 {
        f64::from(self.numerator) * 4.0 / f64::from(self.denominator)
    }
}

impl Default for TimeSignature {
    fn default() -> Self {
        Self::COMMON
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Measure {
    pub id: u64,
    pub start_sec: f64,
    pub tempo_bpm: f64,
    pub time_sig: TimeSignature,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub anchored: bool,
    /// Let ring: the notes that start in this measure keep ringing (derived display, see `ring`).
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub let_ring: bool,
    /// Frozen: no tempo, signature, move or resize; acts as anchored while on.
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub locked: bool,
    /// Repeats (see `repeat`): the first measure of a section, on a real measure only.
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub repeat_start: bool,
    /// The last measure of a section (in score order), with the total number of passes.
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub repeat_end: Option<u8>,
    /// A copy: the id of the earlier measure it repeats. It holds no notes.
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub repeat_of: Option<u64>,
    /// The pass this measure is part of, 0 outside sections.
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub repeat_pass: u8,
}

impl Measure {
    pub fn new(id: u64, start_sec: f64, tempo_bpm: f64, time_sig: TimeSignature) -> Self {
        Self { id, start_sec, tempo_bpm, time_sig, anchored: false, let_ring: false, locked: false, repeat_start: false, repeat_end: None, repeat_of: None, repeat_pass: 0 }
    }

    pub fn is_anchored(&self) -> bool {
        self.anchored || self.locked
    }

    pub fn nominal_duration_sec(&self) -> f64 {
        self.time_sig.beats() * 60.0 / self.tempo_bpm
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tuning {
    pub name: String,
    pub open_strings: Vec<u8>,
}

impl Tuning {
    pub fn standard() -> Self {
        Self { name: "Standard".to_owned(), open_strings: vec![40, 45, 50, 55, 59, 64] }
    }
}

impl Default for Tuning {
    fn default() -> Self {
        Self::standard()
    }
}

/// Ticks per quarter-note beat: every straight division up to 1/64 and every triplet up to 1/64T is a whole number of ticks.
pub const TICKS_PER_BEAT: i64 = 48;

/// A position as a measure and a whole number of ticks into it; it may lie outside the measure (negative before the first, past the end after the last).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TimePos {
    pub measure: u64,
    pub tick: i64,
}

impl TimePos {
    pub const fn new(measure: u64, tick: i64) -> Self {
        Self { measure, tick }
    }

    /// The nearest tick to `beat`.
    pub fn at(measure: u64, beat: f64) -> Self {
        Self::new(measure, (beat * TICKS_PER_BEAT as f64).round() as i64)
    }

    pub fn beat(self) -> f64 {
        self.tick as f64 / TICKS_PER_BEAT as f64
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Technique {
    /// With `link_to`: a legato slide (the destination is not picked again).
    Slide,
    /// With `link_to`: a shift slide (the destination is picked again).
    ShiftSlide,
    Bend,
    Harmonic,
    PalmMute,
    /// With `link_to`: this note is tied to the next one (same pitch, no interruption).
    Tie,
    /// A muted percussive hit: the pitch only selects the string.
    Dead,
    PinchHarmonic,
    /// Bass techniques, written above the note; they sound as a plain note.
    Tap,
    Slap,
    Pop,
}

impl Technique {
    /// Whether the technique only makes sense together with `Note::link_to`.
    pub fn is_link(self) -> bool {
        matches!(self, Self::Slide | Self::ShiftSlide | Self::Bend | Self::Tie)
    }

    pub fn is_slap(self) -> bool {
        matches!(self, Self::Tap | Self::Slap | Self::Pop)
    }

    /// Dead and harmonic notes take no slide, bend or legato link.
    pub fn blocks_links(self) -> bool {
        matches!(self, Self::Dead | Self::Harmonic | Self::PinchHarmonic)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Legato {
    HammerOn,
    PullOff,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegatoLink {
    pub kind: Legato,
    pub from: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GraceKind {
    #[default]
    Acciaccatura,
    Appoggiatura,
    /// Brush stroke, strummed down (ascending pitch) or up; see `stroke`.
    StrokeDown,
    StrokeUp,
    /// The fretted note a bend starts from, attached to its main note (the bent pitch): one tick at the main note's start, never played.
    PreBend,
}

impl GraceKind {
    pub fn is_stroke(self) -> bool {
        matches!(self, Self::StrokeDown | Self::StrokeUp)
    }

    /// Before or on the beat: the kinds that take a length and flip.
    pub fn is_timed(self) -> bool {
        matches!(self, Self::Acciaccatura | Self::Appoggiatura)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraceNote {
    pub main: u64,
    #[serde(default, skip_serializing_if = "is_default")]
    pub kind: GraceKind,
    /// Strokes only: the chord starts on the beat (else it ends there).
    #[serde(default, skip_serializing_if = "is_default")]
    pub on_beat: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub id: u64,
    pub midi: u8,
    pub start: TimePos,
    pub end: TimePos,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub string_fret: Option<(u8, u8)>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub locked_fret: bool,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub technique: Option<Technique>,
    /// Independent of `technique`; never set on a dead note.
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub vibrato: bool,
    /// Drawn in parentheses and played softly; independent of `technique`, allowed on every note.
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub ghost: bool,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub link_to: Option<u64>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub legato: Option<LegatoLink>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub grace_of: Option<GraceNote>,
}

impl Note {
    /// The grace note data of a real grace note (not a brush stroke member).
    pub fn grace(&self) -> Option<GraceNote> {
        self.grace_of.filter(|g| !g.kind.is_stroke())
    }

    /// The stroke data of a brush stroke member that is not the main (last-played) note.
    pub fn stroke(&self) -> Option<GraceNote> {
        self.grace_of.filter(|g| g.kind.is_stroke())
    }

    pub fn new(id: u64, midi: u8, start: TimePos, end: TimePos) -> Self {
        Self { id, midi, start, end, string_fret: None, locked_fret: false, technique: None, vibrato: false, ghost: false, link_to: None, legato: None, grace_of: None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrackRole {
    Guitar,
    Bass,
    Drums,
    Other,
}

/// `volume`, `muted`, `solo`, `spectrogram_collapsed` and the audio paths are live: the app changes
/// them outside the undo history (the paths on save and when locating a file), so undo and redo never
/// restore them (see `with_live_of`). All but the paths belong to the project's state
/// (`UiState::tracks`), not to its file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: u64,
    pub name: String,
    #[serde(deserialize_with = "lenient_role")]
    pub role: TrackRole,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub audio_path: Option<PathBuf>,
    /// Path relative to the project file, tried before `audio_path` (set on save).
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub audio_rel_path: Option<PathBuf>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub offset_sec: f64,
    #[serde(skip, default = "full_volume")]
    pub volume: f32,
    #[serde(skip)]
    pub muted: bool,
    #[serde(skip)]
    pub solo: bool,
    #[serde(skip)]
    pub spectrogram_collapsed: bool,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub use_for_beats: bool,
}

impl Track {
    pub const MAX_VOLUME: f32 = 1.5;

    pub fn new(id: u64, name: impl Into<String>, role: TrackRole) -> Self {
        Self {
            id,
            name: name.into(),
            role,
            audio_path: None,
            audio_rel_path: None,
            offset_sec: 0.0,
            volume: 1.0,
            muted: false,
            solo: false,
            spectrogram_collapsed: false,
            use_for_beats: matches!(role, TrackRole::Drums | TrackRole::Bass),
        }
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = if volume.is_finite() { volume.clamp(0.0, Self::MAX_VOLUME) } else { 1.0 };
    }

    /// This track with the live fields of `live`.
    pub(crate) fn with_live_of(&self, live: &Track) -> Track {
        Track {
            volume: live.volume,
            muted: live.muted,
            solo: live.solo,
            spectrogram_collapsed: live.spectrogram_collapsed,
            audio_path: live.audio_path.clone(),
            audio_rel_path: live.audio_rel_path.clone(),
            ..self.clone()
        }
    }

    pub(crate) fn same_undoable(&self, other: &Track) -> bool {
        self.with_live_of(other) == *other
    }

    pub fn audio_to_project_time(&self, audio_sec: f64) -> f64 {
        audio_sec + self.offset_sec
    }

    pub fn project_to_audio_time(&self, project_sec: f64) -> f64 {
        project_sec - self.offset_sec
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub tracks: Vec<Track>,
    pub source_track: u64,
    #[serde(default, skip_serializing_if = "is_default")]
    pub measures: Vec<Measure>,
    pub next_measure_id: u64,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub tuning: Tuning,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub capo: u8,
    #[serde(default = "default_reference_hz", deserialize_with = "lenient_reference_hz", skip_serializing_if = "is_default_reference_hz")]
    pub reference_hz: f32,
    #[serde(default, skip_serializing_if = "is_default")]
    pub notes: Vec<Note>,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub harmony: Harmony,
    /// What the toolbar's analysis fields hold: a tempo text (empty: automatic) and a time signature
    /// (`None`: automatic). Not undoable.
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub analyse_tempo: String,
    #[serde(default, deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub analyse_sig: Option<TimeSignature>,
}

fn full_volume() -> f32 {
    1.0
}

impl Project {
    pub fn new(first_track: Track, audio_len_sec: f64, bpm: f64, time_sig: TimeSignature) -> Self {
        let mut next_measure_id = 1;
        let measures = generate_measures(0.0, audio_len_sec, bpm, time_sig, &mut next_measure_id);
        Self {
            source_track: first_track.id,
            tracks: vec![first_track],
            measures,
            next_measure_id,
            tuning: Tuning::standard(),
            capo: 0,
            reference_hz: default_reference_hz(),
            notes: Vec::new(),
            harmony: Harmony::default(),
            analyse_tempo: String::new(),
            analyse_sig: None,
        }
    }

    pub fn pitch_ref(&self) -> PitchRef {
        PitchRef::new(self.reference_hz).unwrap_or_default()
    }

    /// A copy of the notes and the grid only (no tracks), enough to preview note edits cheaply.
    pub fn notes_scratch(&self) -> Project {
        Project {
            tracks: Vec::new(),
            source_track: self.source_track,
            measures: self.measures.clone(),
            next_measure_id: self.next_measure_id,
            tuning: self.tuning.clone(),
            capo: self.capo,
            reference_hz: self.reference_hz,
            notes: self.notes.clone(),
            harmony: Harmony::default(),
            analyse_tempo: String::new(),
            analyse_sig: None,
        }
    }

    pub fn note(&self, id: u64) -> Option<&Note> {
        self.notes.iter().find(|n| n.id == id)
    }

    pub(crate) fn note_mut(&mut self, id: u64) -> Option<&mut Note> {
        self.notes.iter_mut().find(|n| n.id == id)
    }

    pub(crate) fn fresh_measure_id(&mut self) -> u64 {
        self.repair_counters();
        let id = self.next_measure_id;
        self.next_measure_id += 1;
        id
    }

    /// Restores the id-counter invariant after loading data written by an older or hand-edited file.
    pub(crate) fn repair_counters(&mut self) {
        let floor = self.measures.iter().map(|m| m.id + 1).max().unwrap_or(1);
        self.next_measure_id = self.next_measure_id.max(floor).max(1);
    }

    pub fn validate(&self) -> Result<(), CoreError> {
        let invalid = |msg: String| Err(CoreError::Invalid(msg));
        if self.tracks.is_empty() {
            return invalid("no audio track".into());
        }
        if !self.tracks.iter().any(|t| t.id == self.source_track) {
            return invalid(format!("source track {} does not exist", self.source_track));
        }
        PitchRef::new(self.reference_hz)?;

        let mut seen = HashSet::new();
        if !self.tracks.iter().all(|t| seen.insert(t.id)) {
            return invalid("duplicate track id".into());
        }
        let mut measure_ids = HashSet::new();
        for m in &self.measures {
            if !measure_ids.insert(m.id) {
                return invalid(format!("duplicate measure id {}", m.id));
            }
            if m.id >= self.next_measure_id {
                return invalid(format!("measure id {} is not below next_measure_id", m.id));
            }
            if !m.time_sig.is_valid() || !(MIN_BPM..=MAX_BPM).contains(&m.tempo_bpm) {
                return invalid(format!("measure {} has an invalid tempo or time signature", m.id));
            }
        }
        let mut note_ids = HashSet::new();
        for n in &self.notes {
            if !note_ids.insert(n.id) {
                return invalid(format!("duplicate note id {}", n.id));
            }
            if !measure_ids.contains(&n.start.measure) || !measure_ids.contains(&n.end.measure) {
                return invalid(format!("note {} refers to a missing measure", n.id));
            }
        }
        crate::repeat::validate(self).map_err(CoreError::Invalid)
    }
}
