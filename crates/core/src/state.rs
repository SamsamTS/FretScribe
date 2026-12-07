//! Per-project view and listening state: what a project looks and sounds like, not its content.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::edit::NotePolicy;
use crate::model::{Project, Track};
use crate::snap::{SnapGrid, SNAP_DIVISIONS};
use crate::tempo::TempoMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewState {
    pub scroll_sec: f64,
    pub pixels_per_sec: f64,
    /// Vertical scroll of the track lanes, in points.
    pub scroll_y: f64,
    /// Visible pitch range `(low, high)` in MIDI; `None` keeps the default.
    pub pitch: Option<(f64, f64)>,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            scroll_sec: 0.0,
            pixels_per_sec: 100.0,
            scroll_y: 0.0,
            pitch: None,
        }
    }
}

/// The live (not undoable) fields of one track.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrackMix {
    pub id: u64,
    pub volume: f32,
    pub muted: bool,
    pub solo: bool,
    pub spectrogram_collapsed: bool,
}

impl Default for TrackMix {
    fn default() -> Self {
        Self { id: 0, volume: 1.0, muted: false, solo: false, spectrogram_collapsed: false }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiState {
    pub view: ViewState,
    pub playhead_sec: f64,
    pub selected_region: Option<(f64, f64)>,
    pub loop_enabled: bool,
    pub note_policy: NotePolicy,
    pub snap_grid: SnapGrid,
    /// Sheet: notes may only cross a main beat when they start on it.
    pub strict_beats: bool,
    /// Sheet: guitar music is written an octave above its sound.
    pub guitar_8vb: bool,
    /// The sheet and tab panel is hidden, leaving only its tool row.
    pub notation_collapsed: bool,
    /// Spectrogram rows shown per track id (only those that differ from the default).
    pub lane_rows: Vec<(u64, u32)>,
    pub spectro_black: f32,
    pub spectro_white: f32,
    /// Constant-Q quality factor of the spectrograms.
    pub spectro_q: f32,
    /// Name of the synth sound; an unknown one is kept but plays as the default.
    pub synth_preset: String,
    pub synth_on: bool,
    /// Only the synth is heard (forces `synth_on`); exclusive with the tracks' solos.
    pub synth_solo: bool,
    pub synth_volume: f32,
    pub focus_enabled: bool,
    pub focus_strength: f32,
    pub speed: f32,
    /// The sync reference track; `None` is the source track.
    pub reference_track: Option<u64>,
    pub tracks: Vec<TrackMix>,
    /// The project was saved to a file at least once, so closing it never deletes this state.
    pub ever_saved: bool,
}

/// Display limits; `analysis::display` re-exports them as `MIN_LEVELS_GAP`, `GAMMA_MIN` and `GAMMA_MAX`.
pub const LEVELS_MIN_GAP: f32 = 0.02;
pub const Q_RANGE: std::ops::RangeInclusive<f32> = 10.0..=120.0;
pub const GAMMA_RANGE: std::ops::RangeInclusive<f32> = 0.2..=5.0;
pub const SPEED_RANGE: std::ops::RangeInclusive<f32> = 0.25..=1.5;

/// `v` within `range`; `default` when it is not finite.
fn clamped(v: f32, default: f32, range: std::ops::RangeInclusive<f32>) -> f32 {
    if v.is_finite() { v } else { default }.clamp(*range.start(), *range.end())
}

/// Black and white display levels in 0..=1 (non-finite values fall back to 0 and 1), at least `LEVELS_MIN_GAP` apart.
pub fn clamp_levels(black: f32, white: f32) -> (f32, f32) {
    let mut black = clamped(black, 0.0, 0.0..=1.0);
    let mut white = clamped(white, 1.0, 0.0..=1.0);
    if white - black < LEVELS_MIN_GAP {
        white = (black + LEVELS_MIN_GAP).min(1.0);
        black = black.min(white - LEVELS_MIN_GAP);
    }
    (black, white)
}

impl UiState {
    /// Clamps every value that has a fixed range (levels keep their minimum gap).
    fn sanitise(&mut self) {
        let default = Self::default();
        self.focus_strength = clamped(self.focus_strength, default.focus_strength, 0.0..=1.0);
        self.synth_volume = clamped(self.synth_volume, default.synth_volume, 0.0..=1.0);
        self.speed = clamped(self.speed, default.speed, SPEED_RANGE);
        (self.spectro_black, self.spectro_white) = clamp_levels(self.spectro_black, self.spectro_white);
        self.spectro_q = clamped(self.spectro_q, default.spectro_q, Q_RANGE);
        let view = &mut self.view;
        if !view.scroll_sec.is_finite() {
            view.scroll_sec = 0.0;
        }
        if !(view.pixels_per_sec.is_finite() && view.pixels_per_sec > 0.0) {
            view.pixels_per_sec = default.view.pixels_per_sec;
        }
        view.scroll_y = if view.scroll_y.is_finite() { view.scroll_y.max(0.0) } else { 0.0 };
        view.pitch = view.pitch.filter(|(lo, hi)| lo.is_finite() && hi.is_finite() && lo < hi);
        if !self.playhead_sec.is_finite() {
            self.playhead_sec = 0.0;
        }
        let mut seen = HashSet::new();
        self.snap_grid.divisions.retain(|d| SNAP_DIVISIONS.contains(d) && seen.insert(*d));
        for t in &mut self.tracks {
            t.volume = clamped(t.volume, 1.0, 0.0..=Track::MAX_VOLUME);
        }
    }

    /// Brings a state that may not match `project` (stale or copied) in line with it: unknown track
    /// ids are dropped and positions are kept within the measures.
    pub fn fit_to(&mut self, project: &Project) {
        self.sanitise();
        let known = |id: u64| project.tracks.iter().any(|t| t.id == id);
        self.tracks.retain(|t| known(t.id));
        self.lane_rows.retain(|(id, _)| known(*id));
        self.reference_track = self.reference_track.filter(|id| known(*id));
        let map = TempoMap::new(&project.measures);
        let end = if map.is_empty() { 0.0 } else { map.grid_end_sec(map.len() - 1) }.max(0.0);
        self.playhead_sec = self.playhead_sec.clamp(0.0, end);
        self.view.scroll_sec = self.view.scroll_sec.min(end);
        self.selected_region = self
            .selected_region
            .map(|(a, b)| (a.min(b).clamp(0.0, end), a.max(b).clamp(0.0, end)))
            .filter(|(a, b)| a < b);
    }

    pub fn apply_mix(&self, project: &mut Project) {
        for t in &mut project.tracks {
            if let Some(mix) = self.tracks.iter().find(|m| m.id == t.id) {
                (t.volume, t.muted, t.solo, t.spectrogram_collapsed) = (mix.volume, mix.muted, mix.solo, mix.spectrogram_collapsed);
            }
        }
    }

    pub fn capture_mix(&mut self, project: &Project) {
        self.tracks = project
            .tracks
            .iter()
            .map(|t| TrackMix { id: t.id, volume: t.volume, muted: t.muted, solo: t.solo, spectrogram_collapsed: t.spectrogram_collapsed })
            .collect();
    }
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            view: ViewState::default(),
            playhead_sec: 0.0,
            selected_region: None,
            loop_enabled: false,
            note_policy: NotePolicy::default(),
            snap_grid: SnapGrid::default(),
            strict_beats: true,
            guitar_8vb: true,
            notation_collapsed: false,
            lane_rows: Vec::new(),
            spectro_black: 0.0,
            spectro_white: 1.0,
            spectro_q: 40.0,
            synth_preset: "Acoustic".to_owned(),
            synth_on: false,
            synth_solo: false,
            synth_volume: 0.5,
            focus_enabled: false,
            focus_strength: 0.5,
            speed: 1.0,
            reference_track: None,
            tracks: Vec::new(),
            ever_saved: false,
        }
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/core/state.rs"]
mod tests;
