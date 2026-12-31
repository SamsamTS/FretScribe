//! Everything an open project needs besides the window: model, undo, audio data, player, caches,
//! background jobs. UI-free except for the egui types the widgets own (caches, view controller).

use fretscribe_ui::kit::ToastKind;
use std::cell::{Ref, RefMut};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::form::parse_tempo;
use crate::harmony::{self, Analysed, Units, POINT_TOLERANCE_SEC};
use fretscribe_analysis::harmony::{BeatHarmony, HarmonyResult};
use fretscribe_analysis::sync::SyncCandidate;
use fretscribe_analysis::Levels;
use fretscribe_audio::{Player, SpeedMode};
use fretscribe_core::perform::{performance, PlayedNote};
use fretscribe_core::Uuid;
use fretscribe_core::{parse_key, shift_track, MeasureFit, NotePolicy, NoteTimes, Project, ProjectEdit, ProjectFile, SnapGrid, TempoMap, TimeSignature, UiState, UndoStack, NO_CHORD};
use fretscribe_notation::staff::{self, StaffLayout, StaffOptions};
use fretscribe_notation::tab::{assign_tabs, assign_tabs_ranges, TabOptions};
use fretscribe_ui::nav::{PitchRange, ViewState};
use fretscribe_ui::note_editor::{Cycle, Keymap, NoteEditor};
use fretscribe_ui::tracks::{blocks, LaneHarmony};
use fretscribe_ui::{RegionSelection, SpectroCache, SpectroStyle, TabViewState, TrackLanesState, ViewController, ViewTuning};

use crate::autosave::AutosavePolicy;
use std::collections::HashMap;

use crate::jobs::{self, Job};
use crate::loader::{LoadEvent, LoadJob};
use crate::luts::LutSet;
use crate::paths;
use crate::player_sync::{self, PlayerCall};
use crate::settings::{Settings, SharedSettings};
use crate::store::AudioStore;
use crate::writer::Throttle;

pub const SYNC_CONFIDENT: f32 = 0.6;
/// The project with its repeat copies written out, when it has any.
fn expanded(p: &Project) -> Option<fretscribe_core::repeat::Expanded> {
    p.measures.iter().any(|m| m.repeat_of.is_some()).then(|| fretscribe_core::repeat::expand(p))
}

/// Quiet time after the last change before the performance is rebuilt.
pub const PERFORMANCE_DEBOUNCE: Duration = Duration::from_millis(120);
const FULL_PITCH: PitchRange = PitchRange { lo: 35.5, hi: 84.5 };

pub struct Toast {
    pub text: String,
    pub error: bool,
    pub kind: ToastKind,
    pub born: Instant,
    /// The notes of a note action's message: the next one about the same notes takes its place while it is shown.
    pub action: Option<Vec<u64>>,
}

impl Toast {
    pub fn new(text: impl Into<String>, error: bool) -> Self {
        Self::of(text, if error { ToastKind::Error } else { ToastKind::Info })
    }

    pub fn of(text: impl Into<String>, kind: ToastKind) -> Self {
        Self { text: text.into(), error: kind == ToastKind::Error, kind, born: Instant::now(), action: None }
    }
}

/// Detected tempos: BPM and confidence, best first.
pub type Tempos = Vec<(f64, f64)>;

/// Analysis results, each with the inputs it was computed from: a request with the same inputs reuses them.
#[derive(Default)]
pub struct Analyses {
    pub tempo: Option<(String, Tempos)>,
    pub pitch: Option<(String, fretscribe_analysis::pitchref::PitchRefEstimate)>,
    /// Per track: the reference track it was aligned against and the candidates.
    pub sync: HashMap<u64, (u64, Vec<SyncCandidate>)>,
}

#[derive(Default)]
pub struct Jobs {
    pub autofit: Option<Job<Vec<MeasureFit>>>,
    /// The measure analysis of "Analyse", with the time signature it was asked for.
    pub analyse: Option<(Option<TimeSignature>, Job<HarmonyResult>)>,
    pub chords: Option<(Units, Job<Vec<BeatHarmony>>)>,
    pub tempo: Option<(String, Job<Tempos>)>,
    pub pitch: Option<(String, Job<fretscribe_analysis::pitchref::PitchRefEstimate>)>,
    pub sync: Vec<(u64, Job<Vec<SyncCandidate>>)>,
}

/// Share of the view's width: the playhead closer than this to the right edge moves the view, which
/// then shows it this far from the left.
const FOLLOW_MARGIN: f64 = 0.1;

impl Jobs {
    /// Any background analysis job (not the track loads) is running.
    pub fn any(&self) -> bool {
        self.autofit.is_some() || self.analyse.is_some() || self.chords.is_some() || self.tempo.is_some() || self.pitch.is_some() || !self.sync.is_empty()
    }
}

pub struct Session {
    pub project: Project,
    pub project_id: Uuid,
    /// Where this tab's recovery copy goes; copies of one project in two tabs get different ones.
    pub recovery: PathBuf,
    pub path: Option<PathBuf>,
    pub ui: UiState,
    /// When the state file is due.
    state_file: Throttle<UiState>,
    pub undo: UndoStack,
    pub store: AudioStore,
    pub player: Option<Player>,
    pub ctl: ViewController,
    pub times: NoteTimes,
    /// The project with its repeat copies written out, which the views draw; none without copies.
    pub shown: Option<fretscribe_core::repeat::Expanded>,
    /// Where the pointer was when the note editor last had no gesture, for folding copies onto their source.
    pub gesture_anchor: f64,
    /// How far the copy under `gesture_anchor` lies from its source, to place the ghost.
    pub gesture_offset: f64,
    pub revision: u64,
    pub editor: NoteEditor,
    pub keymap: Keymap,
    /// Commands of the header tool grid, applied by the note editor next frame.
    pub tool_actions: Vec<fretscribe_ui::note_editor::NoteAction>,
    /// Alt state of the current frame: inverts the snapping of track seeks.
    pub alt_held: bool,
    pub tab_state: TabViewState,
    pub tab_opts: TabOptions,
    pub staff: StaffLayout,
    pub staff_dirty: bool,
    pub lanes: TrackLanesState,
    pub cache: SpectroCache,
    pub luts: LutSet,
    pub style: SpectroStyle,
    pub region: Option<RegionSelection>,
    pub reference_track: u64,
    /// What the synth plays: rebuilt once the edits have settled.
    pub performance: Arc<[PlayedNote]>,
    performance_due: Option<Instant>,
    /// The app settings, shared with the shell.
    pub settings: SharedSettings,
    pub dirty: bool,
    /// The original holds content this app dropped: until a Save As succeeds, saving asks for a file.
    pub protected: bool,
    /// The dialog that says so is open.
    pub lossy_warning: bool,
    pub edits_since_autosave: u32,
    pub last_autosave: Instant,
    pub loads: Vec<LoadJob>,
    /// Spectrogram recomputation after a Q change; a newer change replaces (cancels) it.
    pub requant: Option<LoadJob>,
    /// Where navigation input is read, from the previous frame's layout.
    pub nav_regions: Option<fretscribe_ui::NavRegions>,
    /// The Q the spectrograms were last (re)computed with.
    pub q_applied: f32,
    pub jobs: Jobs,
    pub sync_on_ready: Vec<u64>,
    pub analyses: Analyses,
    /// An uncertain alignment: the offset popup of this track opens with the candidates.
    pub sync_open: Option<u64>,
    pub toasts: Vec<Toast>,
    /// The cycling action of the latest undo step.
    cycle: Option<Cycle>,
    pub synced: Vec<PlayerCall>,
    /// The player is bound to the selected region (Ctrl/Shift+Space or the play-selection button); plain play ignores it.
    pub play_region: bool,
    pub audio_len_sec: f64,
    pub exact: Option<fretscribe_ui::note_editor::ExactFields>,
    /// The edited note on screen when the exact edit opened: the dialog goes beside it.
    pub exact_at: Option<egui::Rect>,
    pub export: Option<crate::export_form::ExportForm>,
    pub import: Option<crate::import_form::ImportPanel>,
    pub pending_delete: Option<fretscribe_ui::GridEvent>,
    /// A repeat edit waiting for the choice on the notes in its way: the event, their number, whether they can move.
    pub pending_conflict: Option<(fretscribe_ui::GridEvent, usize, bool)>,
    /// The repeat whose count was just changed: quick further changes join its undo step.
    pub count_burst: Option<(usize, std::time::Instant)>,
    /// During an offset drag: whether it has recorded its undo step.
    pub offset_drag: Option<bool>,
    /// The measure last clicked in the header, where a Shift+click range starts.
    pub measure_anchor: Option<u64>,
    /// "Edit measures" is on. Not saved.
    pub edit_measures: bool,
    /// What "Analyse" is told: the tempo field and the time signature (`None`: found).
    /// The dialog warning that "Analyse" makes one time signature of several is open.
    pub confirm_analyse: bool,
    pub harmony: Option<Analysed>,
}

fn style_of(ui: &UiState, settings: &Settings, luts: &LutSet) -> SpectroStyle {
    SpectroStyle { levels: Levels::new(ui.spectro_black, ui.spectro_white), gamma: settings.spectro_gamma, lut: luts.luts[luts.index_of(&settings.lut_name)].clone() }
}

/// A playhead this close to the end of the region counts as having reached it (playback stops a few frames short).
const END_MARGIN_SEC: f64 = 0.05;

impl Session {
    pub fn new(file: ProjectFile, mut ui: UiState, path: Option<PathBuf>, store: AudioStore, settings: &SharedSettings, luts: LutSet) -> Self {
        let ProjectFile { project_id, mut project, history, lossy, .. } = file;
        ui.fit_to(&project);
        ui.apply_mix(&mut project);
        let prefs = settings.borrow();
        let policy = prefs.undo_policy;
        let mut undo = history.filter(|_| prefs.keep_history_in_file).map_or_else(|| UndoStack::with_policy(policy), |h| UndoStack::from_saved(h, &project, policy));
        if path.is_some() {
            // As opened; recovered projects clear this again (`open_file_with`).
            undo.mark_saved();
        }
        let nav = ViewState { scroll_sec: ui.view.scroll_sec, scroll_y: ui.view.scroll_y, pixels_per_sec: ui.view.pixels_per_sec };
        let shown = expanded(&project);
        let times = shown.as_ref().map_or(&project, |e| &e.project).note_times();
        let audio_len_sec = project.measures.last().map_or(0.0, |m| m.start_sec);
        let (keymap, keymap_error) = crate::settings::settings_dir().map_or_else(|| (Keymap::default(), None), |d| Keymap::load_or_default(&d.join("keymap.json")));
        let first = performance(shown.as_ref().map_or(&project, |e| &e.project), prefs.auto_vibrato).into();
        let mut s = Self {
            reference_track: ui.reference_track.unwrap_or(project.source_track),
            style: style_of(&ui, &prefs, &luts),
            region: ui.selected_region.and_then(|(a, b)| RegionSelection::normalised(a, b, f64::MAX)),
            project_id,
            recovery: PathBuf::new(),
            path,
            undo,
            store,
            player: None,
            ctl: ViewController::new(nav, &ViewTuning::DEFAULT, FULL_PITCH),
            times,
            revision: 1,
            editor: NoteEditor::default(),
            keymap,
            tool_actions: Vec::new(),
            alt_held: false,
            tab_state: TabViewState::default(),
            tab_opts: TabOptions::default(),
            staff: StaffLayout::default(),
            shown,
            gesture_anchor: 0.0,
            gesture_offset: 0.0,
            staff_dirty: true,
            lanes: TrackLanesState::default(),
            cache: SpectroCache::default(),
            luts,
            performance: first,
            performance_due: None,
            settings: settings.clone(),
            dirty: false,
            protected: lossy,
            lossy_warning: lossy,
            edits_since_autosave: 0,
            last_autosave: Instant::now(),
            loads: Vec::new(),
            requant: None,
            nav_regions: None,
            q_applied: ui.spectro_q,
            jobs: Jobs::default(),
            sync_on_ready: Vec::new(),
            analyses: Analyses::default(),
            sync_open: None,
            toasts: Vec::new(),
            cycle: None,
            synced: Vec::new(),
            play_region: false,
            audio_len_sec,
            exact: None,
            exact_at: None,
            export: None,
            import: None,
            pending_delete: None,
            pending_conflict: None,
            count_burst: None,
            offset_drag: None,
            state_file: Throttle::new(UiState::default()),
            measure_anchor: None,
            edit_measures: false,
            confirm_analyse: false,
            harmony: None,
            ui,
            project,
        };
        drop(prefs);
        s.restore_view();
        // Only what changes from here on is written.
        s.state_file = Throttle::new(s.state().clone());
        s.recompute_staff();
        if let Some(e) = keymap_error {
            s.toast(e, true);
        }
        s
    }

    pub fn prefs(&self) -> Ref<'_, Settings> {
        self.settings.borrow()
    }

    pub fn prefs_mut(&self) -> RefMut<'_, Settings> {
        self.settings.borrow_mut()
    }

    pub fn autosave_policy(&self) -> AutosavePolicy {
        let p = self.prefs();
        AutosavePolicy { enabled: p.autosave_enabled, interval_secs: p.autosave_secs, every_edits: p.autosave_every_edits }
    }

    pub fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.toasts.push(Toast::new(text, error));
    }

    pub fn toast_kind(&mut self, text: impl Into<String>, kind: ToastKind) {
        self.toasts.push(Toast::of(text, kind));
    }

    /// A note action's message about `notes` (see [`Toast::action`]).
    pub fn toast_action(&mut self, text: impl Into<String>, notes: Vec<u64>) {
        self.toasts.push(Toast { action: Some(notes), ..Toast::of(text, ToastKind::Info) });
    }

    pub fn name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_stem())
            .map_or_else(|| self.project.track(self.project.source_track).map_or_else(|| "Project".into(), |t| t.name.clone()), |s| s.to_string_lossy().into_owned())
    }

    // ---- audio loading -------------------------------------------------------------------

    pub fn attach_player(&mut self, player: Option<Player>) {
        self.player = player;
        self.push_tracks_to_player();
        self.player_resync(true);
    }

    pub fn output_rate(&self) -> u32 {
        self.player.as_ref().map_or(48_000, Player::output_rate)
    }

    /// Starts loading the audio of the given tracks (ids already in the project).
    pub fn load_tracks(&mut self, tracks: Vec<(u64, PathBuf)>) {
        if !tracks.is_empty() {
            self.loads.push(LoadJob::spawn(tracks, self.output_rate(), self.ui.spectro_q));
        }
    }

    pub fn missing_audio(&self) -> Vec<(u64, PathBuf)> {
        self.project.tracks.iter().filter(|t| paths::has_audio(t) && paths::resolve_audio(self.path.as_deref(), t).is_none()).map(|t| (t.id, t.audio_path.clone().unwrap_or_default())).collect()
    }

    pub fn load_project_audio(&mut self) {
        let found: Vec<_> = self.project.tracks.iter().filter_map(|t| paths::resolve_audio(self.path.as_deref(), t).map(|p| (t.id, p))).collect();
        self.load_tracks(found);
    }

    fn push_tracks_to_player(&mut self) {
        let tracks = self.store.prepared_tracks(&self.project);
        if let Some(Err(e)) = self.player.as_ref().map(|p| p.set_prepared_tracks(tracks)) {
            self.toast(format!("Audio: {e}"), true);
        }
    }

    /// Applies loader events; returns true while something is still loading.
    pub fn poll_loads(&mut self) -> bool {
        let mut events = Vec::new();
        for job in self.loads.iter_mut().chain(self.requant.as_mut()) {
            events.extend(job.poll(&mut self.store));
        }
        self.loads.retain(|j| !j.is_finished());
        self.requant.take_if(|j| j.is_finished());
        let (mut ready, mut spectro) = (false, false);
        for e in events {
            match e {
                LoadEvent::Progress { .. } => {}
                LoadEvent::TrackReady { id, duration_sec } => {
                    ready = true;
                    self.audio_len_sec = self.audio_len_sec.max(duration_sec);
                    self.start_sync_if_needed(id, duration_sec);
                }
                LoadEvent::SpectrogramUpdated { .. } | LoadEvent::SpectrogramDone { .. } => spectro = true,
                LoadEvent::TrackFailed { id, error } => self.toast(format!("Track {id}: {error}"), true),
                LoadEvent::Finished => {}
            }
        }
        if ready {
            self.push_tracks_to_player();
            self.player_resync(true);
            self.store.set_beat_times_from(&self.project);
            self.request_chords();
        }
        if spectro {
            self.revision += 1;
        }
        !self.loads.is_empty() || self.requant.is_some()
    }

    // ---- model edits ---------------------------------------------------------------------

    pub fn push(&mut self, edit: ProjectEdit, merge: bool) {
        self.count_burst = None;
        self.cycle = None;
        if merge {
            self.undo.push_merged(edit)
        } else {
            self.undo.push(edit)
        }
        // Tempo, signature or position edits can leave the end of the audio without grid.
        let loaded = self.store.shared_audio_end(&self.project);
        if let Some(cover) = (loaded > 0.0).then(|| self.project.cover_audio(loaded)).flatten() {
            self.undo.push_merged(cover);
        }
        self.after_edit();
    }

    /// A change of what the project file holds that is not an undoable edit.
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
        self.edits_since_autosave += 1;
    }

    pub fn after_edit(&mut self) {
        self.mark_dirty();
        self.refresh();
    }

    /// Recomputes what depends on the project after any change (edit, undo, load).
    pub fn refresh(&mut self) {
        self.refresh_model();
        self.player_resync(false);
    }

    fn refresh_model(&mut self) {
        self.shown = expanded(&self.project);
        self.times = self.view_project().note_times();
        self.store.set_beat_times_from(&self.project);
        self.staff_dirty = true;
        self.revision += 1;
        self.performance_due = Some(Instant::now() + PERFORMANCE_DEBOUNCE);
        self.request_chords();
    }

    /// Runs the chord and key analysis when what it reads has changed. Not an edit.
    fn request_chords(&mut self) {
        let Some(t) = self.store.tracks.get(&self.project.source_track) else { return };
        let units = harmony::units(&self.project, t.duration_sec);
        if self.harmony.as_ref().is_some_and(|a| a.units == units) {
            self.jobs.chords = None;
        } else if self.jobs.chords.as_ref().is_none_or(|(u, _)| *u != units) {
            self.jobs.chords = Some((units.clone(), jobs::chords(t.mono.clone(), t.sample_rate, units)));
        }
    }

    /// Replaces the measures with those of a new analysis, asking first if that loses time signatures.
    pub fn request_analyse(&mut self) {
        let first = self.project.measures.first().map(|m| m.time_sig);
        if self.project.measures.iter().any(|m| Some(m.time_sig) != first) {
            self.confirm_analyse = true;
        } else {
            self.start_analyse();
        }
    }

    pub fn start_analyse(&mut self) {
        let tempo = match parse_tempo(&self.project.analyse_tempo) {
            Ok(tempo) => tempo,
            Err(e) => return self.toast(e, true),
        };
        let Some(t) = self.store.tracks.get(&self.project.source_track) else { return self.toast("The source track is not loaded yet", true) };
        let options = harmony::options(tempo, self.project.analyse_sig, harmony::points(&self.project), self.project.pitch_ref());
        self.jobs.analyse = Some((self.project.analyse_sig, jobs::harmony(t.mono.clone(), t.sample_rate, options)));
    }

    pub fn apply_analysis(&mut self, result: &HarmonyResult, meter: Option<TimeSignature>) {
        let hint = parse_tempo(&self.project.analyse_tempo).unwrap_or_default();
        let Some(grid) = harmony::grid_of(result, meter, harmony::source_offset(&self.project), hint) else {
            return self.toast("The analysis found no measures", true);
        };
        let len = self.store.shared_audio_end(&self.project);
        match self.project.replace_measures(grid, if len > 0.0 { len } else { self.audio_len_sec }, self.ui.note_policy) {
            Ok(edit) => {
                self.push(edit, false);
                if !result.tempo_hint_matched {
                    self.toast_kind("The tempo was not matched: check the measures", ToastKind::Warning);
                }
                self.run_auto_fit();
            }
            Err(e) => self.toast(e.to_string(), true),
        }
    }

    /// An edit that cannot fail.
    fn edit_with(&mut self, label: &str, f: impl FnOnce(&mut Project)) {
        self.edit(label, |p| {
            f(p);
            Ok::<_, std::convert::Infallible>(())
        });
    }

    /// Adds a point at `sec` on the shared timeline.
    pub fn add_point(&mut self, sec: f64) {
        let at = sec - harmony::source_offset(&self.project);
        self.edit_with("Add point", |p| p.harmony.pin(at, None, POINT_TOLERANCE_SEC));
        self.request_analyse();
    }

    /// Removes the point on the barline of measure `index`.
    pub fn clear_point(&mut self, index: usize) {
        let Some(at) = self.project.measures.get(index).map(|m| m.start_sec - harmony::source_offset(&self.project)) else { return };
        self.edit_with("Clear point", |p| p.harmony.pins.retain(|pin| (pin - at).abs() > POINT_TOLERANCE_SEC));
    }

    pub fn clear_points(&mut self) {
        self.edit_with("Clear points", |p| p.harmony.pins.clear());
    }

    /// A chord or key typed in the lane; an empty text returns to the analysed one.
    pub fn set_harmony(&mut self, keys: bool, spans: &[(f64, f64)], text: &str) {
        let text = text.trim();
        let key = parse_key(text);
        if keys && !text.is_empty() && key.is_none() {
            return self.toast("Not a key: type C, Am or A minor", true);
        }
        self.edit_with(if keys { "Set key" } else { "Set chord" }, |p| {
            for &span in spans {
                if keys {
                    p.harmony.set_key_edit(span, key);
                } else {
                    p.harmony.set_chord_edit(span, (!text.is_empty()).then(|| text.to_owned()));
                }
            }
        });
    }

    /// What the source lane shows: the analysis with the user's edits.
    pub fn lane_harmony(&self) -> Option<LaneHarmony> {
        let a = self.harmony.as_ref().filter(|a| a.units.source == self.project.source_track)?;
        Some(LaneHarmony::new(&a.beats, &a.units.bar_starts, &self.project.harmony))
    }

    /// Where each chord of the lane starts on the shared timeline; "no chord" has no name.
    pub fn chord_names(&self) -> Vec<(f64, String)> {
        let chords = self.lane_harmony().map(|h| h.chords).unwrap_or_default();
        let offset = harmony::source_offset(&self.project);
        blocks(&chords).into_iter().map(|b| &chords[b.start]).filter(|u| u.label != NO_CHORD).map(|u| (u.from + offset, u.label.clone())).collect()
    }

    /// A barline dragged in "Edit measures" also becomes a point.
    pub fn move_barline(&mut self, index: usize, start_sec: f64, ripple: bool, policy: NotePolicy) {
        let offset = harmony::source_offset(&self.project);
        self.edit("Move barline", |p| {
            let old = p.measures.get(index).map(|m| m.start_sec - offset);
            p.move_measure_start(index, start_sec, ripple, policy)?;
            p.harmony.pin(start_sec - offset, old, POINT_TOLERANCE_SEC);
            Ok::<_, fretscribe_core::EditError>(())
        });
    }

    /// Rebuilds a due performance and hands it to the player; true while one is still waiting.
    pub fn poll_performance(&mut self) -> bool {
        if self.performance_due.is_some_and(|due| Instant::now() >= due) {
            self.flush_performance();
        }
        self.performance_due.is_some()
    }

    fn flush_performance(&mut self) {
        if self.performance_due.is_some() {
            self.rebuild_performance();
        }
    }

    pub fn rebuild_performance(&mut self) {
        self.performance_due = None;
        let auto_vibrato = self.prefs().auto_vibrato;
        self.performance = performance(self.view_project(), auto_vibrato).into();
        self.player_resync(false);
    }

    pub fn undo_redo(&mut self, redo: bool) {
        self.undo_redo_by(redo, 1);
    }

    /// Undoes (or redoes) up to `steps` entries, refreshing once.
    pub fn undo_redo_by(&mut self, redo: bool, steps: usize) {
        self.cycle = None;
        let before: Vec<u64> = self.project.tracks.iter().map(|t| t.id).collect();
        let mut done = false;
        for _ in 0..steps {
            let step = if redo { self.undo.redo(&mut self.project) } else { self.undo.undo(&mut self.project) };
            if step.is_none() {
                break;
            }
            done = true;
        }
        if self.undo.take_diverged() {
            self.toast("History no longer matches the project and was cleared", true);
        }
        if !done {
            return;
        }
        let keep: Vec<u64> = self.editor.selection.ids.iter().copied().filter(|id| self.project.note(*id).is_some()).collect();
        self.editor.selection.set(keep);
        self.dirty = true;
        self.sync_tracks();
        let restored = self.project.tracks.iter().filter(|t| !before.contains(&t.id));
        self.load_tracks(restored.filter_map(|t| paths::resolve_audio(self.path.as_deref(), t).map(|p| (t.id, p))).collect());
        self.refresh_model();
        self.player_resync(true);
    }

    /// Keeps the audio (loaded, loading and playing) of the project's tracks only.
    pub fn sync_tracks(&mut self) {
        let alive: Vec<u64> = self.project.tracks.iter().map(|t| t.id).collect();
        self.store.retain(&alive);
        self.loads.iter_mut().chain(self.requant.as_mut()).for_each(|j| j.retain(&alive));
        if !alive.contains(&self.reference_track) {
            self.reference_track = self.project.source_track;
        }
        self.push_tracks_to_player();
    }

    /// What the views draw: the project with its repeat copies written out.
    pub fn view_project(&self) -> &Project {
        self.shown.as_ref().map_or(&self.project, |e| &e.project)
    }

    /// The selection with every occurrence of its notes, as the views draw it.
    pub fn shown_selection(&self) -> Vec<u64> {
        self.with_copies(&self.editor.selection.ids)
    }

    /// `ids` and the ids of their repeat copies.
    pub fn with_copies(&self, ids: &[u64]) -> Vec<u64> {
        self.shown.as_ref().map_or_else(|| ids.to_vec(), |e| fretscribe_ui::repeats::with_copies(ids, e))
    }

    /// The note a drawn note stands for: itself, or the original of a copy.
    pub fn source(&self, id: u64) -> u64 {
        fretscribe_ui::repeats::source_id(self.shown.as_ref(), id)
    }

    pub fn recompute_staff(&mut self) {
        let opts = StaffOptions { beat_rule: self.ui.strict_beats, guitar_octave: self.ui.guitar_8vb, ..StaffOptions::default() };
        self.staff = staff::layout(&self.view_project().notes, &self.view_project().measures, &opts);
        self.staff_dirty = false;
    }

    /// Gives a tab to the notes of an opened project that have none; returns the unplaceable ones.
    /// Existing tabs stay: they are what was saved, and what the history expects.
    pub fn infer_missing(&mut self) -> Vec<u64> {
        let times = self.project.note_times();
        let mut solved = self.project.notes.clone();
        let unplaced = assign_tabs(&mut solved, &times, &self.project.tuning, self.project.capo, &self.tab_opts);
        for (note, solved) in self.project.notes.iter_mut().zip(solved) {
            note.string_fret = note.string_fret.or(solved.string_fret);
        }
        unplaced
    }

    /// Pushes a note edit with the tab it calls for (the edited notes' neighbourhood only) as one
    /// undo step: a change left outside the history would make it diverge.
    pub fn push_note_edit(&mut self, edit: ProjectEdit, cycle: Option<Cycle>, affected: &[u64]) {
        let backwards = self.prefs().tab_options.propagate_backwards;
        let opts = &self.tab_opts;
        let tab: Result<_, std::convert::Infallible> = self.project.try_edit(edit.label(), |p| {
            let times = p.note_times();
            let edited: Vec<usize> = (0..p.notes.len()).filter(|&i| affected.contains(&p.notes[i].id)).collect();
            assign_tabs_ranges(&mut p.notes, &times, &p.tuning, p.capo, opts, &edited, backwards);
            Ok(())
        });
        let Ok((tab, ())) = tab;
        let merge = cycle.is_some() && cycle == self.cycle;
        self.push(edit.merge(tab), merge);
        self.cycle = cycle;
    }

    /// One undoable edit around any model mutation; errors become a toast.
    pub fn edit<T, E: std::fmt::Display>(&mut self, label: &str, f: impl FnOnce(&mut Project) -> Result<T, E>) -> Option<T> {
        match self.project.try_edit(label, f) {
            Ok((edit, v)) => {
                self.push(edit, false);
                Some(v)
            }
            Err(e) => {
                self.toast(e.to_string(), true);
                None
            }
        }
    }

    pub fn set_tuning_capo(&mut self, tuning: fretscribe_core::Tuning, capo: u8) {
        let edit = fretscribe_ui::tab_view::apply_tuning(&mut self.project, tuning, capo, &self.tab_opts);
        self.push(edit, false);
        self.player_resync(true);
    }

    pub fn set_reference_hz(&mut self, hz: f32) {
        match self.project.set_reference(hz) {
            Ok(edit) => self.push(edit, false),
            Err(e) => self.toast(e.to_string(), true),
        }
    }

    /// The changes of one drag make a single undo step.
    pub fn shift_track(&mut self, id: u64, offset_sec: f64, move_notes: bool) {
        match shift_track(&mut self.project, id, offset_sec, move_notes) {
            Ok(edit) => {
                self.push(edit, self.offset_drag == Some(true));
                self.offset_drag = self.offset_drag.map(|_| true);
            }
            Err(e) => self.toast(e.to_string(), true),
        }
        self.push_tracks_to_player();
    }

    pub fn cancel_offset_drag(&mut self) {
        if self.offset_drag.take() == Some(true) {
            self.undo_redo(false);
            self.undo.forget_redo();
        }
    }

    // ---- background jobs -----------------------------------------------------------------

    /// Aligns the barlines to the onsets of the beat-analysis tracks, if there are any. The barlines the user
    /// placed are where they want them.
    pub fn run_auto_fit(&mut self) {
        let inputs = self.store.onset_inputs(&self.project);
        if inputs.is_empty() {
            return;
        }
        let offset = harmony::source_offset(&self.project);
        let pins = &self.project.harmony.pins;
        let mut measures = self.project.measures.clone();
        measures.iter_mut().filter(|m| pins.iter().any(|p| (p + offset - m.start_sec).abs() <= POINT_TOLERANCE_SEC)).for_each(|m| m.locked = true);
        self.jobs.autofit = Some(jobs::auto_fit(inputs, measures));
    }

    /// Right after "Analyse" the alignment joins its undo step.
    pub fn apply_auto_fit(&mut self, results: &[MeasureFit]) {
        let ends: Vec<_> = results.iter().map(|&r| Some(r)).collect();
        match self.project.auto_fit(&ends, self.ui.note_policy) {
            Ok(edit) => {
                let merge = self.undo.undo_label() == Some("Analyse measures");
                self.push(edit, merge);
            }
            Err(e) => self.toast(e.to_string(), true),
        }
    }

    /// What the tempo detection reads: the loaded beat-analysis tracks, their offsets and roles.
    pub fn tempo_key(&self) -> String {
        let p = &self.project;
        p.tracks.iter().filter(|t| t.use_for_beats && self.store.tracks.contains_key(&t.id)).map(|t| format!("{}:{}:{:?};", t.id, t.offset_sec, t.role)).collect()
    }

    /// What the pitch detection reads: the source track and the region.
    pub fn pitch_key(&self) -> String {
        format!("{}:{}:{:?}", self.project.source_track, self.store.tracks.contains_key(&self.project.source_track), self.region.map(|r| (r.start_sec, r.end_sec)))
    }

    /// Detects the tempo unless it is known for the current inputs or running.
    pub fn request_tempo(&mut self) {
        let key = self.tempo_key();
        if self.jobs.tempo.is_some() || self.analyses.tempo.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        let inputs = self.store.onset_inputs(&self.project);
        if inputs.is_empty() {
            self.analyses.tempo = Some((key, Vec::new()));
            return;
        }
        self.jobs.tempo = Some((key, jobs::auto_tempo(inputs)));
    }

    /// Estimates the reference pitch unless it is known for the current inputs or running.
    pub fn request_pitch(&mut self) {
        let key = self.pitch_key();
        if self.jobs.pitch.is_some() || self.analyses.pitch.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        let Some(t) = self.store.tracks.get(&self.project.source_track) else { return };
        let region = self.region.map(|r| (r.start_sec, r.end_sec));
        self.jobs.pitch = Some((key, jobs::pitch_reference(t.mono.clone(), t.sample_rate, region)));
    }

    /// Aligns `id` to the reference track; known candidates are applied again without a new run.
    pub fn start_sync(&mut self, id: u64) {
        if let Some((_, c)) = self.analyses.sync.get(&id).filter(|(r, _)| *r == self.reference_track) {
            let c = c.clone();
            return self.apply_sync(id, &c);
        }
        let (Some(reference), Some(other)) = (self.store.tracks.get(&self.reference_track), self.store.tracks.get(&id)) else { return };
        let job = jobs::sync((reference.mono.clone(), reference.sample_rate), (other.mono.clone(), other.sample_rate), fretscribe_analysis::sync::SyncOptions::default());
        self.jobs.sync.retain(|(t, _)| *t != id);
        self.jobs.sync.push((id, job));
    }

    fn start_sync_if_needed(&mut self, id: u64, duration: f64) {
        if !self.sync_on_ready.contains(&id) {
            return;
        }
        self.sync_on_ready.retain(|t| *t != id);
        let reference = self.store.tracks.get(&self.reference_track).map(|t| t.duration_sec);
        if id != self.reference_track && jobs::needs_sync(reference.unwrap_or(duration), duration) {
            self.start_sync(id);
        }
    }

    /// Collects finished jobs and applies their results. Returns true while any is running.
    pub fn poll_jobs(&mut self) -> bool {
        if let Some(results) = self.jobs.autofit.as_mut().and_then(|job| job.poll()) {
            self.jobs.autofit = None;
            self.apply_auto_fit(&results);
        }
        if let Some((result, meter)) = self.jobs.analyse.as_mut().and_then(|(meter, job)| Some((job.poll()?, *meter))) {
            self.jobs.analyse = None;
            self.apply_analysis(&result, meter);
        }
        if let Some(beats) = self.jobs.chords.as_mut().and_then(|(_, job)| job.poll()) {
            self.harmony = self.jobs.chords.take().map(|(units, _)| Analysed { units, beats });
            self.revision += 1;
        }
        // A job that died would never be replaced.
        self.jobs.analyse.take_if(|(_, j)| !j.is_running());
        self.jobs.chords.take_if(|(_, j)| !j.is_running());
        if let Some(cands) = self.jobs.tempo.as_mut().and_then(|(_, j)| j.poll()) {
            self.analyses.tempo = self.jobs.tempo.take().map(|(k, _)| (k, cands));
        }
        if let Some(est) = self.jobs.pitch.as_mut().and_then(|(_, j)| j.poll()) {
            self.analyses.pitch = self.jobs.pitch.take().map(|(k, _)| (k, est));
        }
        let mut finished = Vec::new();
        self.jobs.sync.retain_mut(|(id, job)| match job.poll() {
            Some(c) => {
                finished.push((*id, c));
                false
            }
            None => true,
        });
        for (id, candidates) in finished {
            self.apply_sync(id, &candidates);
            self.analyses.sync.insert(id, (self.reference_track, candidates));
        }
        self.jobs.any()
    }

    fn apply_sync(&mut self, id: u64, candidates: &[SyncCandidate]) {
        let Some(best) = candidates.first().cloned() else {
            return self.toast("Could not align the track automatically", true);
        };
        let ambiguous = candidates.get(1).is_some_and(|c| c.confidence > best.confidence * 0.8);
        let name = self.project.track(id).map_or_else(String::new, |t| t.name.clone());
        if best.confidence < SYNC_CONFIDENT || ambiguous {
            self.sync_open = Some(id);
            return;
        }
        self.shift_track(id, best.offset_sec, false);
        self.toast_kind(format!("Track '{name}' aligned: {:+.1} ms (confidence {:.0}%)", best.offset_sec * 1000.0, best.confidence * 100.0), ToastKind::Success);
    }

    /// One undoable step: re-solves the string/fret of every note that is not locked.
    pub fn reinfer_tab(&mut self) {
        let opts = self.tab_opts.clone();
        let unplaced = self.edit("Re-infer tab", |p| {
            let times = p.note_times();
            let (tuning, capo) = (p.tuning.clone(), p.capo);
            Ok::<_, std::convert::Infallible>(assign_tabs(&mut p.notes, &times, &tuning, capo, &opts))
        });
        if let Some(u) = unplaced.filter(|u| !u.is_empty()) {
            self.toast(format!("{} notes cannot be played in this tuning", u.len()), true);
        }
    }

    // ---- player --------------------------------------------------------------------------

    /// The synth solo takes over the sound (the synth is heard whatever its own switch says, which stays as it was); any track solo is released.
    pub fn set_synth_solo(&mut self, on: bool) {
        self.ui.synth_solo = on;
        if on {
            self.project.tracks.iter_mut().for_each(|t| t.solo = false);
        }
        self.player_resync(false);
    }

    /// Pushes what changed since the last call (everything when `all`).
    pub fn player_resync(&mut self, all: bool) {
        let Some(player) = &self.player else { return };
        let keep_pitch = self.prefs().keep_pitch;
        let mix = if self.ui.synth_on || self.ui.synth_solo { self.ui.synth_volume } else { 0.0 };
        let mut next = player_sync::full_sync(&self.project, &self.ui, self.ui.speed, keep_pitch, mix, &self.performance);
        if !self.play_region {
            next.iter_mut().for_each(|c| {
                if let PlayerCall::Region(r) = c {
                    *r = None;
                }
            });
        }
        let calls = if all { next.clone() } else { player_sync::diff(&self.synced, &next) };
        player_sync::apply(player, &calls);
        self.synced = next;
    }

    /// Follows the player: playhead, auto-scroll. Returns true while playing.
    pub fn poll_player(&mut self) -> bool {
        let Some(player) = &self.player else { return false };
        let playing = player.is_playing();
        if playing {
            self.ui.playhead_sec = player.position_sec();
            if self.settings.borrow().follow_playhead {
                let view = self.ctl.current.timeline();
                let width = self.ctl.width();
                let x = (self.ui.playhead_sec - view.scroll_sec) * view.pixels_per_sec;
                if x < 0.0 || x > width * (1.0 - FOLLOW_MARGIN) {
                    self.ctl.scroll_to(self.ui.playhead_sec, FOLLOW_MARGIN);
                }
            }
        }
        playing
    }

    /// A tab out of sight never plays.
    pub fn pause(&self) {
        if let Some(p) = self.player.as_ref().filter(|p| p.is_playing()) {
            p.pause();
        }
    }

    pub fn toggle_play(&mut self) {
        self.play_pause(false);
    }

    /// Pauses when playing; otherwise switches the loop on or off and plays the selected region, resuming from the
    /// playhead when it is inside the region and from the region start when it is not. Without a selection it plays
    /// from the playhead like plain play.
    pub fn play_selection(&mut self, looped: bool) {
        if !self.player.as_ref().is_some_and(|p| p.is_playing()) {
            self.ui.loop_enabled = looped;
            if let Some(r) = self.region.filter(|r| !(r.start_sec..r.end_sec - END_MARGIN_SEC).contains(&self.ui.playhead_sec)) {
                self.seek(r.start_sec);
            }
        }
        self.play_pause(self.region.is_some());
    }

    /// Pauses, or plays from the playhead with the player bound to the selected region or not.
    fn play_pause(&mut self, bound: bool) {
        let Some(player) = &self.player else { return };
        if player.is_playing() {
            player.pause();
            return;
        }
        self.play_region = bound;
        self.flush_performance();
        self.player_resync(false);
        if let Some(p) = &self.player {
            p.seek(self.ui.playhead_sec);
            p.play();
        }
    }

    pub fn stop(&mut self) {
        if let Some(p) = &self.player {
            p.stop();
        }
        self.ui.playhead_sec = self.region.filter(|_| self.play_region).map_or(0.0, |r| r.start_sec);
    }

    /// A seek made on the tracks: snaps to the grid division, or to the beat when none is selected, while the view
    /// toolbar's snap is on (Alt inverts).
    pub fn seek_snapped(&mut self, sec: f64) {
        let sec = if self.prefs().overview_snap != self.alt_held {
            let divisions = if self.ui.snap_grid.divisions.is_empty() { vec![1] } else { self.ui.snap_grid.divisions.clone() };
            TempoMap::new(&self.project.measures).snap_to_grid(sec, &SnapGrid { divisions })
        } else {
            sec
        };
        self.seek(sec);
    }

    pub fn seek(&mut self, sec: f64) {
        self.ui.playhead_sec = sec.max(0.0);
        if let Some(p) = &self.player {
            p.seek(self.ui.playhead_sec);
        }
    }

    pub fn set_speed(&mut self, speed: f32, keep_pitch: bool) {
        self.ui.speed = speed;
        self.prefs_mut().keep_pitch = keep_pitch;
        self.player_resync(false);
    }

    // ---- persistence ---------------------------------------------------------------------

    /// Applies the parts of `ui` that live in the widgets while the project is open.
    fn restore_view(&mut self) {
        if let Some((lo, hi)) = self.ui.view.pitch {
            let range = fretscribe_ui::nav::PitchRange { lo, hi };
            (self.ctl.pitch.target, self.ctl.pitch.current) = (range, range);
        }
        self.lanes.restore_rows(&self.ui.lane_rows);
    }

    /// `ui` brought up to date with what the widgets and the mixer hold.
    pub fn state(&mut self) -> &UiState {
        let ui = &mut self.ui;
        ui.view.scroll_sec = self.ctl.target.scroll_sec;
        ui.view.pixels_per_sec = self.ctl.target.pixels_per_sec;
        ui.view.scroll_y = self.ctl.target.scroll_y;
        ui.view.pitch = Some((self.ctl.pitch.target.lo, self.ctl.pitch.target.hi));
        ui.lane_rows = self.lanes.saved_rows();
        ui.selected_region = self.region.map(|r| (r.start_sec, r.end_sec));
        ui.reference_track = Some(self.reference_track);
        ui.ever_saved |= self.path.is_some();
        ui.capture_mix(&self.project);
        ui
    }

    /// The state file's new content when it is due (see `Throttle::due`).
    pub fn due_state(&mut self, now: Instant, flush: bool) -> Result<Option<Vec<u8>>, Duration> {
        self.state();
        self.state_file.due(&self.ui, now, flush)
    }

    /// The project file to write.
    pub fn snapshot(&self) -> ProjectFile {
        let mut file = ProjectFile::new(self.project.clone());
        file.project_id = self.project_id;
        file.history = self.prefs().keep_history_in_file.then(|| self.undo.to_saved()).flatten();
        file
    }

    /// The file a plain save writes to without asking for one.
    pub fn save_target(&self, as_new: bool) -> Option<PathBuf> {
        self.path.clone().filter(|_| !as_new && !self.protected)
    }

    /// The name offered by Save As; never the original's while it is protected.
    pub fn suggested_name(&self) -> String {
        if self.protected {
            format!("{} (copy)", self.name())
        } else {
            self.name()
        }
    }

    /// Saves to `path` (keeping a `.bak` of the previous file) and records relative audio paths.
    /// Saving an already saved project to another file gives it a new id. Nothing changes on failure.
    pub fn save_to(&mut self, path: &Path) -> Result<(), String> {
        let mut file = self.snapshot();
        if self.path.as_deref().is_some_and(|old| !paths::same_file(old, path)) {
            file.project_id = Uuid::new_v4();
        }
        paths::relocate(&mut file.project, self.path.as_deref(), path);
        if path.exists() {
            let _ = std::fs::copy(path, path.with_extension("fsc.bak"));
        }
        fretscribe_core::save_project(path, &file).map_err(|e| e.to_string())?;
        if self.project_id != file.project_id {
            self.state_file.invalidate();
        }
        (self.project, self.project_id) = (file.project, file.project_id);
        self.path = Some(path.to_owned());
        (self.dirty, self.protected) = (false, false);
        self.undo.mark_saved();
        Ok(())
    }

    /// Recomputes every loaded spectrogram with the new Q, replacing a recompute still running.
    /// Waits (the toolbar asks again each frame) while the initial load is running.
    pub fn q_changed(&mut self) {
        if !self.loads.is_empty() {
            return;
        }
        self.q_applied = self.ui.spectro_q;
        let tracks = self.store.tracks.iter().map(|(id, t)| (*id, t.mono.clone(), t.sample_rate)).collect();
        self.requant = Some(LoadJob::requantise(tracks, self.ui.spectro_q));
    }

    pub fn display_changed(&mut self) {
        self.style = style_of(&self.ui, &self.settings.borrow(), &self.luts);
        self.revision += 1;
    }

    pub fn speed_mode(&self) -> SpeedMode {
        if self.prefs().keep_pitch {
            SpeedMode::PreservePitch
        } else {
            SpeedMode::ChangePitch
        }
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/app/session.rs"]
mod tests;
