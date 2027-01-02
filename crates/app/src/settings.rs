//! Persistent user settings (JSON in the per-user config directory).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use fretscribe_analysis::{clamp_gamma, APP_GAMMA, APP_WHITE};
use fretscribe_core::{clamp_levels, read_over, SnapGrid, UiState, UndoPolicy, Uuid};
use fretscribe_ui::toolbar_layout::ToolbarState;
use fretscribe_ui::{LaneOptions, TabPrefs};
use serde::{Deserialize, Serialize};

pub const MAX_RECENT: usize = 12;
pub const MAX_THUMBNAIL_BYTES: usize = 64;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecentProject {
    pub path: PathBuf,
    pub name: String,
    pub last_opened_unix: u64,
    pub thumbnail: Option<Vec<u8>>,
}

/// How the window was when the app last closed; restored on the next start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowMode {
    #[default]
    Normal,
    Maximized,
    Fullscreen,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub recent: Vec<RecentProject>,
    pub window_size: Option<(f32, f32)>,
    pub window_mode: WindowMode,
    pub snap_grid: SnapGrid,
    pub open_last_project_on_start: bool,
    pub accent: Option<[u8; 3]>,
    pub autosave_enabled: bool,
    pub autosave_secs: u32,
    pub autosave_every_edits: u32,
    pub undo_policy: UndoPolicy,
    pub keep_history_in_file: bool,
    /// With `snap_grid` and `spectro_white`, what a project without saved state starts from.
    pub spectro_black: f32,
    pub spectro_white: f32,
    pub spectro_gamma: f32,
    pub lut_name: String,
    pub keep_pitch: bool,
    pub follow_playhead: bool,
    pub overview_snap: bool,
    /// Playback only: vibrato on held single notes.
    pub auto_vibrato: bool,
    pub lane_options: LaneOptions,
    pub tab_options: TabPrefs,
    pub toolbar: ToolbarState,
    pub export_tempo_tolerance_pct: f64,
    pub export_trim_trailing: bool,
    pub export_chords: bool,
    pub export_min_repeat_bars: usize,
    pub export_max_endings: usize,
    pub export_format: fretscribe_export::Format,
    pub export_gp_format: fretscribe_export::GpFormat,
    /// The folder the last import came from.
    pub import_dir: Option<PathBuf>,
    pub export_musicxml: fretscribe_export::MusicXmlOptions,
    /// Keys this version does not know, kept when saving.
    #[serde(flatten)]
    pub unknown: serde_json::Map<String, serde_json::Value>,
}

/// The settings file is not a JSON object.
pub struct SettingsProblem {
    pub message: String,
    /// It could not be copied aside, so it must not be overwritten.
    pub keep_original: bool,
}

/// The JSON object in a file (a byte order mark is allowed); `Ok(None)` when there is no file.
fn read_object(path: &Path) -> Result<Option<serde_json::Map<String, serde_json::Value>>, String> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let json = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    serde_json::from_slice(json).map(Some).map_err(|e| e.to_string())
}

pub fn state_path(dir: &Path, project_id: Uuid) -> PathBuf {
    dir.join("state").join(format!("{project_id}.json"))
}

/// A project's saved state over `base`; a missing or unreadable file gives `base`.
pub fn load_state(path: &Path, base: UiState) -> UiState {
    match read_object(path) {
        Ok(Some(file)) => read_over(base, file),
        _ => base,
    }
}

/// The one live copy of the app-wide preferences.
pub type SharedSettings = Rc<RefCell<Settings>>;

impl Default for Settings {
    fn default() -> Self {
        Self {
            recent: Vec::new(),
            window_size: None,
            window_mode: WindowMode::default(),
            snap_grid: SnapGrid::default(),
            open_last_project_on_start: false,
            accent: None,
            autosave_enabled: true,
            autosave_secs: 30,
            autosave_every_edits: 20,
            undo_policy: UndoPolicy::default(),
            keep_history_in_file: true,
            spectro_black: 0.0,
            spectro_white: APP_WHITE,
            spectro_gamma: APP_GAMMA,
            lut_name: "Heat".to_owned(),
            keep_pitch: true,
            follow_playhead: true,
            overview_snap: true,
            auto_vibrato: false,
            lane_options: LaneOptions::default(),
            tab_options: TabPrefs::default(),
            toolbar: ToolbarState::default(),
            export_tempo_tolerance_pct: fretscribe_export::ExportOptions::default().tempo_tolerance_pct,
            export_trim_trailing: true,
            export_chords: false,
            export_min_repeat_bars: fretscribe_export::ExportOptions::default().min_repeat_bars,
            export_max_endings: fretscribe_export::ExportOptions::default().max_endings,
            export_format: fretscribe_export::Format::default(),
            export_gp_format: fretscribe_export::GpFormat::default(),
            import_dir: None,
            export_musicxml: fretscribe_export::MusicXmlOptions::default(),
            unknown: serde_json::Map::new(),
        }
    }
}

pub fn settings_dir() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    var("APPDATA").or_else(|| var("XDG_CONFIG_HOME")).or_else(|| var("HOME").map(|h| h.join(".config"))).map(|d| d.join("fretscribe"))
}

impl Settings {
    /// Reads each value on its own: a bad one only defaults itself. A file that is not a JSON
    /// object is copied to `<name>.bad` and gives the defaults.
    pub fn load(path: &Path) -> (Self, Option<SettingsProblem>) {
        let (mut settings, problem) = match read_object(path) {
            Ok(file) => (file.map_or_else(Self::default, |f| read_over(Self::default(), f)), None),
            Err(e) => {
                let bad = path.with_extension("json.bad");
                let copied = std::fs::copy(path, &bad);
                let fate = match &copied {
                    Ok(_) => format!("a copy is in {}", bad.display()),
                    Err(c) => format!("it could not be copied ({c}), so settings will not be saved"),
                };
                let message = format!("Could not read {}: {e}. Using the defaults; {fate}", path.display());
                (Self::default(), Some(SettingsProblem { message, keep_original: copied.is_err() }))
            }
        };
        settings.sanitise();
        (settings, problem)
    }

    pub fn push_recent(&mut self, mut entry: RecentProject) {
        if let Some(t) = &mut entry.thumbnail {
            t.truncate(MAX_THUMBNAIL_BYTES);
        }
        self.recent.retain(|r| r.path != entry.path);
        self.recent.insert(0, entry);
        self.recent.truncate(MAX_RECENT);
    }

    pub fn remove_recent(&mut self, path: &Path) {
        self.recent.retain(|r| r.path != path);
    }

    /// The state a project without one starts from.
    pub fn new_project_ui(&self) -> UiState {
        UiState { snap_grid: self.snap_grid.clone(), spectro_black: self.spectro_black, spectro_white: self.spectro_white, ..UiState::default() }
    }

    fn sanitise(&mut self) {
        (self.spectro_black, self.spectro_white) = clamp_levels(self.spectro_black, self.spectro_white);
        self.spectro_gamma = clamp_gamma(self.spectro_gamma);
        self.recent.truncate(MAX_RECENT);
        self.toolbar.sanitise();
        for t in self.recent.iter_mut().filter_map(|r| r.thumbnail.as_mut()) {
            t.truncate(MAX_THUMBNAIL_BYTES);
        }
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/app/settings.rs"]
mod tests;
