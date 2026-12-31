//! The eframe application: a tab per project in the title bar, each with its own screen (home, new project
//! form, creating, editor); file dialogs, settings, autosave and recovery.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui::{self, Context};
use fretscribe_audio::Player;
use fretscribe_core::{load_autosave, load_project, ProjectFile, Track, UiState, Uuid};
use fretscribe_ui::kit::{self, Btn, ButtonKind as Bk, Modal};
use fretscribe_ui::tabs::{Close, TabId, TabList};
use fretscribe_ui::theme;
use fretscribe_ui::title_bar::{self, TabEvent, TabItem};

use crate::autosave::{self, autosave_path, decide_recovery, origin_path, Recovery};
use crate::editor;
use crate::export_form::{export_to, ExportForm};
use crate::form::{build_project, guess_role, project_name, Built, Validated};
use crate::form_ui::{FormAction, FormState};
use crate::harmony;
use crate::home::{show_home, HomeAction, TileStatus};
use crate::import_form::{self, ImportPanel};
use crate::instance::Server;
use crate::jobs::{self, Job};
use crate::jobs::{mono_peaks_thumbnail, EstimateUpdate, FormEstimates};
use crate::loader::{LoadEvent, LoadJob};
use crate::luts::{create_lut_dir, lut_dir, LutSet};
use crate::paths;
use crate::session::{Session, Toast, PERFORMANCE_DEBOUNCE};
use crate::settings::{load_state, settings_dir, state_path, RecentProject, Settings, SharedSettings, WindowMode};
use crate::store::AudioStore;
use crate::tabs::{self, Kind, Open};
use crate::writer::{Throttle, Writer};
use crate::Request;
use fretscribe_analysis::harmony::HarmonyResult;
use fretscribe_core::PitchRef;
use fretscribe_ui::note_editor::NoteAction;

const PROJECT_EXT: &str = "fretscribe";
const IMPORT_EXTS: [&str; 7] = ["musicxml", "xml", "mxl", "gp", "gp3", "gp4", "gp5"];
const AUDIO_EXTS: [&str; 7] = ["mp3", "wav", "flac", "ogg", "m4a", "aac", "aiff"];
const TOAST_SECS: f32 = 6.0;
/// How many messages can be reviewed.
const TOAST_HISTORY: usize = 100;
const APP_NAME: &str = "FretScribe";

/// What a freshly created project hands to its session: the running load, tracks to sync and the opened output.
struct NewProject {
    job: Option<LoadJob>,
    sync_ids: Vec<u64>,
    player: Option<Player>,
}

struct Creating {
    job: LoadJob,
    store: AudioStore,
    form: Validated,
    main_role: fretscribe_core::TrackRole,
    ids: Vec<(u64, PathBuf)>,
    progress: (f32, String),
    /// The output device opened to read its rate, reused by the new session.
    player: Option<Player>,
    /// Of the main file, once it is decoded.
    duration: Option<f64>,
    analysis: Option<Job<HarmonyResult>>,
}

struct FormScreen {
    state: FormState,
    estimates: FormEstimates,
    files: Vec<(PathBuf, fretscribe_core::TrackRole)>,
}

enum Screen {
    Home,
    Form(Box<FormScreen>),
    Creating(Box<Creating>),
    Editor(Box<Session>),
}

impl Screen {
    fn dirty(&self) -> bool {
        matches!(self, Screen::Editor(s) if s.dirty)
    }

    fn kind(&self) -> Kind {
        match self {
            Screen::Home => Kind::Home,
            Screen::Editor(s) => s.path.clone().map_or(Kind::Other, Kind::Project),
            _ => Kind::Other,
        }
    }

    /// The tab's title and tooltip.
    fn labels(&self) -> (String, String) {
        match self {
            Screen::Home => ("New tab".into(), "New tab".into()),
            Screen::Form(_) => ("New project".into(), "New project".into()),
            Screen::Creating(c) => (c.form.name.clone(), format!("Creating {}", c.form.name)),
            Screen::Editor(s) => (s.name(), s.path.as_ref().map_or_else(|| s.name(), |p| p.display().to_string())),
        }
    }
}

/// Tabs still to close, one by one; `quit` closes the window after the last.
struct Closing {
    queue: VecDeque<TabId>,
    quit: bool,
}

struct Recover {
    file: ProjectFile,
    autosave: PathBuf,
    saved_path: Option<PathBuf>,
}

pub struct App {
    tabs: TabList<Screen>,
    settings: SharedSettings,
    settings_path: PathBuf,
    /// When the settings file is due; `None` when it must not be overwritten.
    settings_file: Option<Throttle<Settings>>,
    settings_dir: PathBuf,
    luts: LutSet,
    /// The palette folder to offer creating, when none was found.
    missing_lut_dir: Option<PathBuf>,
    writer: Writer,
    /// Each tab's messages shown lately, oldest first: those younger than [`TOAST_SECS`] are on screen.
    toasts: HashMap<TabId, Vec<Toast>>,
    history_open: bool,
    /// The tab the Save / Discard / Cancel question is about.
    confirm: Option<TabId>,
    closing: Option<Closing>,
    recover: Vec<Recover>,
    allow_close: bool,
    /// The tab drawn last frame.
    shown: Option<TabId>,
    /// Requests of later launches.
    instance: Option<Server>,
    last_size: Option<(f32, f32)>,
    window_mode: WindowMode,
    home_status: Option<(Instant, HashMap<PathBuf, TileStatus>)>,
    tile_cache: TileCache,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, open: Option<PathBuf>, instance: Option<Server>) -> Self {
        instance.iter().for_each(|i| i.wake_with(&cc.egui_ctx));
        let dir = settings_dir().unwrap_or_else(|| PathBuf::from("."));
        let settings_path = dir.join("settings.json");
        let (settings, problem) = Settings::load(&settings_path);
        if let Some([r, g, b]) = settings.accent {
            theme::set_accent(egui::Color32::from_rgb(r, g, b));
        }
        theme::install_fonts(&cc.egui_ctx);
        kit::install(&cc.egui_ctx);
        theme::apply(&cc.egui_ctx);
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let found_lut_dir = lut_dir(&exe_dir, &workspace);
        let luts = LutSet::scan(found_lut_dir.as_deref());
        let clean = autosave::was_clean_exit(&dir);
        let _ = autosave::mark_running(&dir);
        let keep_original = problem.as_ref().is_some_and(|p| p.keep_original);
        let mut app = Self {
            settings_file: (!keep_original).then(|| Throttle::new(settings.clone())),
            tabs: TabList::new(Screen::Home),
            last_size: settings.window_size,
            window_mode: settings.window_mode,
            settings: Rc::new(RefCell::new(settings)),
            settings_path,
            settings_dir: dir,
            luts,
            missing_lut_dir: found_lut_dir.is_none().then(|| exe_dir.join("LUT")),
            writer: Writer::spawn(),
            toasts: HashMap::new(),
            history_open: false,
            confirm: None,
            closing: None,
            recover: Vec::new(),
            allow_close: false,
            shown: None,
            instance,
            home_status: None,
            tile_cache: TileCache::new(),
        };
        if let Some(p) = problem {
            app.toast(p.message, true);
        }
        if !clean {
            app.find_recoveries();
        }
        if app.recover.is_empty() {
            let target = open.or_else(|| {
                let settings = app.settings.borrow();
                settings.open_last_project_on_start.then(|| settings.recent.first().map(|r| r.path.clone())).flatten()
            });
            if let Some(path) = target.filter(|p| p.exists()) {
                let first = app.tabs.active_id();
                app.open_path(&path, first);
            }
        }
        app
    }

    fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.toast_to(self.tabs.active_id(), Toast::new(text, error));
    }

    fn toast_to(&mut self, t: TabId, toast: Toast) {
        self.toasts.entry(t).or_default().push(toast);
    }

    fn session(&mut self, t: TabId) -> Option<&mut Session> {
        match self.tabs.get_mut(t) {
            Some(Screen::Editor(s)) => Some(s),
            _ => None,
        }
    }

    fn kinds(&self) -> Vec<(TabId, Kind)> {
        self.tabs.iter().map(|(id, s)| (id, s.kind())).collect()
    }

    /// Whether a dialog of the app or of the shown tab has the window's attention.
    fn dialog_open(&mut self) -> bool {
        let active = self.tabs.active_id();
        self.confirm.is_some() || !self.recover.is_empty() || self.missing_lut_dir.is_some() || self.session(active).is_some_and(|s| s.lossy_warning || !s.missing_audio().is_empty())
    }

    /// Hands the writer whatever changed in the open projects' states and in the settings; returns
    /// how long a change still held back has to wait.
    fn persist(&mut self, flush: bool) -> Option<Duration> {
        let now = Instant::now();
        let mut waits = Vec::new();
        for (_, screen) in self.tabs.iter_mut() {
            if let Screen::Editor(s) = screen {
                let due = s.due_state(now, flush);
                waits.extend(self.writer.write_due(due, || state_path(&self.settings_dir, s.project_id)));
            }
        }
        let settings = self.settings_file.as_mut().and_then(|file| {
            let due = file.due(&self.settings.borrow(), now, flush);
            self.writer.write_due(due, || self.settings_path.clone())
        });
        waits.into_iter().chain(settings).min()
    }

    /// Removes the state of a project that is discarded without ever having had a file.
    fn discard_state(&self, project_id: Uuid) {
        self.writer.remove(state_path(&self.settings_dir, project_id));
    }

    /// Gives the tab's project a recovery copy of its own: tabs holding copies of one project differ.
    fn assign_recovery(&mut self, t: TabId) {
        let Some(id) = self.session(t).map(|s| s.project_id) else { return };
        let used: Vec<PathBuf> = self.tabs.iter().filter(|(o, _)| *o != t).filter_map(|(_, s)| if let Screen::Editor(s) = s { Some(s.recovery.clone()) } else { None }).collect();
        let path = (0..).map(|copy| autosave_path(&self.settings_dir, id, copy)).find(|p| !used.contains(p));
        if let (Some(path), Some(s)) = (path, self.session(t)) {
            s.recovery = path;
        }
    }

    // ---- recovery ------------------------------------------------------------------------

    fn find_recoveries(&mut self) {
        let Ok(entries) = std::fs::read_dir(self.settings_dir.join("autosave")) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|e| e != "autosave") {
                continue;
            }
            let Ok(Some(mut file)) = load_autosave(&path) else { continue };
            // Without its original (gone, or another project now) the copy is restored as a project without a file.
            let (saved, original_lossy) = autosave::original_of(&path, file.project_id).unzip();
            // This app's recovery copy of a lossy project reads whole: the original still needs protecting.
            file.lossy |= original_lossy == Some(true);
            let modified = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
            let decision = decide_recovery(modified(&path), saved.as_deref().and_then(modified), saved.is_some(), false);
            if decision == Recovery::OfferRestore {
                self.recover.push(Recover { file, autosave: path, saved_path: saved });
            }
        }
    }

    fn recovery_dialog(&mut self, ctx: &Context) {
        let Some(r) = self.recover.first() else { return };
        let name = r.saved_path.as_ref().and_then(|p| p.file_stem()).map_or_else(|| "an unsaved project".to_owned(), |s| s.to_string_lossy().into_owned());
        let mut buttons = vec![Btn::new("Discard", "trash", Bk::Secondary), Btn::new("Restore recovered version", "check", Bk::Primary)];
        if r.saved_path.is_some() {
            buttons.insert(1, Btn::new("Open the saved version", "import", Bk::Secondary));
        }
        let (picked, ()) = Modal::new("Recovered work", &buttons).show(ctx, "recover", |ui| {
            ui.label(format!("FretScribe did not close properly. A newer recovery copy of {name} exists."));
        });
        let Some(picked) = picked else { return };
        let choice = if picked == buttons.len() - 1 {
            0
        } else if picked == 0 {
            2
        } else {
            1
        };
        let r = self.recover.remove(0);
        match choice {
            0 => {
                let host = self.host_for_open(r.saved_path.as_deref());
                self.open_file(host, r.file, r.saved_path, true);
                if let Some(s) = self.session(host) {
                    s.recovery = r.autosave;
                }
            }
            1 => {
                if let Some(p) = &r.saved_path {
                    let from = self.tabs.active_id();
                    self.open_path(p, from);
                }
                self.writer.discard_recovery(r.autosave);
            }
            _ => {
                let id = r.file.project_id;
                if r.saved_path.is_none() && !load_state(&state_path(&self.settings_dir, id), UiState::default()).ever_saved {
                    self.discard_state(id);
                }
                self.writer.discard_recovery(r.autosave);
            }
        }
    }

    // ---- palette folder ------------------------------------------------------------------

    fn lut_dir_dialog(&mut self, ctx: &Context) {
        let Some(dir) = &self.missing_lut_dir else { return };
        const BUTTONS: [Btn; 2] = [Btn::new("Not now", "close", Bk::Secondary), Btn::new("Create", "check", Bk::Primary)];
        let (picked, ()) = Modal::new("Colour map folder", &BUTTONS).show(ctx, "lut_dir", |ui| {
            ui.label("The LUT folder is missing. Create it with the built-in colour maps as templates?");
            ui.label(egui::RichText::new(dir.display().to_string()).family(theme::mono()));
        });
        let Some(picked) = picked else { return };
        let create = picked == 1;
        let Some(dir) = self.missing_lut_dir.take().filter(|_| create) else { return };
        if let Err(e) = create_lut_dir(&dir) {
            self.toast(format!("Could not create {}: {e}", dir.display()), true);
            return;
        }
        self.luts = LutSet::scan(Some(&dir));
        for (_, screen) in self.tabs.iter_mut() {
            if let Screen::Editor(s) = screen {
                s.luts = self.luts.clone();
            }
        }
    }

    // ---- tabs ----------------------------------------------------------------------------

    fn set_screen(&mut self, t: TabId, screen: Screen) {
        if let Some(slot) = self.tabs.get_mut(t) {
            *slot = screen;
        }
    }

    /// What closing a project, saved or discarded, leaves on disk: its state and the settings
    /// flushed, its recovery copy removed.
    fn finish_tab(&mut self, t: TabId) {
        self.persist(true);
        if let Some(Screen::Editor(s)) = self.tabs.get(t) {
            self.writer.discard_recovery(s.recovery.clone());
            // `persist` just brought `ui` up to date.
            if !s.ui.ever_saved {
                self.discard_state(s.project_id);
            }
        }
    }

    /// Closes a tab without asking. The last one becomes an empty tab, and an empty last tab closes the window.
    fn close_tab(&mut self, ctx: &Context, t: TabId) {
        let was_home = matches!(self.tabs.get(t), Some(Screen::Home));
        self.finish_tab(t);
        self.toasts.remove(&t);
        if !matches!(self.tabs.close(t), Close::Last) {
            return;
        }
        if was_home {
            self.allow_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else {
            self.set_screen(t, Screen::Home);
        }
    }

    fn request_close(&mut self, ctx: &Context, ids: Vec<TabId>, quit: bool) {
        self.closing = Some(Closing { queue: ids.into(), quit });
        self.advance_close(ctx);
    }

    /// Closes the queued tabs up to one with unsaved changes, which is selected and asked about.
    fn advance_close(&mut self, ctx: &Context) {
        while let Some(c) = &mut self.closing {
            let Some(t) = c.queue.pop_front() else {
                if c.quit {
                    self.allow_close = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                self.closing = None;
                return;
            };
            match self.tabs.get(t) {
                None => {}
                Some(s) if s.dirty() => {
                    self.tabs.select(t);
                    self.confirm = Some(t);
                    return;
                }
                Some(_) => self.close_tab(ctx, t),
            }
        }
    }

    fn tab_events(&mut self, ctx: &Context, events: Vec<TabEvent>) {
        // No switching or closing under a dialog or in the middle of a drag; the strip's own reordering goes on.
        let locked = self.dialog_open() || self.closing.is_some();
        let dragging = ctx.dragged_id().is_some();
        for e in events {
            match e {
                _ if locked => {}
                TabEvent::Move(id, to) => self.tabs.move_to(id, to),
                _ if dragging => {}
                TabEvent::Select(id) => self.tabs.select(id),
                TabEvent::Next => self.tabs.cycle(true),
                TabEvent::Previous => self.tabs.cycle(false),
                TabEvent::New => {
                    self.tabs.add(Screen::Home);
                }
                TabEvent::Close(id) => self.request_close(ctx, vec![id], false),
                TabEvent::CloseOthers(id) => self.request_close(ctx, self.tabs.others(id), false),
                TabEvent::CloseRight(id) => self.request_close(ctx, self.tabs.right_of(id), false),
            }
        }
    }

    /// The tab that takes opening `path`: a home tab (selected), else a new one.
    fn host_for_open(&mut self, path: Option<&Path>) -> TabId {
        let active = self.tabs.active_id();
        let plan = tabs::plan_open(&self.kinds(), active, path.unwrap_or(Path::new("")));
        match plan {
            Open::Reuse(t) => {
                self.tabs.select(t);
                t
            }
            _ => self.tabs.add(Screen::Home),
        }
    }

    /// Opens a project file: in the tab that has it, else a home tab, else a new one. `from` is the tab the request
    /// came from; a home tab it leaves behind is closed. Nothing changes when the file cannot be read.
    fn open_path(&mut self, path: &Path, from: TabId) {
        if let Open::Existing(t) = tabs::plan_open(&self.kinds(), self.tabs.active_id(), path) {
            self.tabs.select(t);
            if from != t && matches!(self.tabs.get(from), Some(Screen::Home)) {
                self.tabs.close(from);
            }
            return;
        }
        match load_project(path) {
            Ok(file) => {
                let host = self.host_for_open(Some(path));
                self.open_file(host, file, Some(path.to_owned()), false);
            }
            Err(e) => self.toast(format!("Could not open {}: {e}", path.display()), true),
        }
    }

    /// Serves the launches that handed their file over: the window comes forward and opens it. They wait while a
    /// dialog is open (or a recovery is offered); a file dialog blocks the frames altogether.
    fn serve_launches(&mut self, ctx: &Context) {
        while !self.dialog_open() && self.closing.is_none() {
            let Some(open) = self.instance.as_ref().and_then(Server::next) else { return };
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            if let Some(path) = open {
                let from = self.tabs.active_id();
                self.open_path(&path, from);
            }
        }
    }

    fn pick_project(&mut self, from: TabId) {
        if let Some(p) = project_dialog().pick_file() {
            self.open_path(&p, from);
        }
    }

    // ---- import --------------------------------------------------------------------------

    /// Asks for a notation file when none is given, and reads it; a failure is a toast.
    fn read_notation(&mut self, path: Option<PathBuf>) -> Option<ImportPanel> {
        let path = path.or_else(|| {
            let dir = self.settings.borrow().import_dir.clone().filter(|d| d.is_dir());
            let mut dialog = rfd::FileDialog::new().set_title("Import").add_filter("MusicXML and Guitar Pro", &IMPORT_EXTS);
            if let Some(d) = dir {
                dialog = dialog.set_directory(d);
            }
            dialog.pick_file()
        })?;
        let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        let ext = path.extension().map_or_else(String::new, |e| e.to_string_lossy().into_owned());
        let bytes = std::fs::metadata(&path).map_err(|e| e.to_string()).and_then(|m| {
            if m.len() > fretscribe_import::MAX_BYTES as u64 {
                Err("The file is too big".into())
            } else {
                std::fs::read(&path).map_err(|e| e.to_string())
            }
        });
        match bytes.and_then(|b| ImportPanel::new(name.clone(), &ext, b)) {
            Ok(panel) => {
                self.settings.borrow_mut().import_dir = path.parent().map(Path::to_path_buf);
                Some(panel)
            }
            Err(e) => {
                self.toast(format!("Could not import {name}: {e}"), true);
                None
            }
        }
    }

    /// The notes go into the open project of tab `t`, through the form of its session.
    fn import_into(&mut self, t: TabId, path: Option<PathBuf>) {
        if self.session(t).is_none_or(|s| s.import.is_some()) {
            return;
        }
        let panel = self.read_notation(path);
        if let Some(s) = self.session(t) {
            s.import = panel;
        }
    }

    /// From a home tab: the new-project form, with the notes to import and no main audio chosen yet.
    fn import_home(&mut self, t: TabId, path: Option<PathBuf>) {
        let Some(panel) = self.read_notation(path) else { return };
        let mut state = FormState::new(PathBuf::new(), panel.name(), false);
        state.import = Some(panel);
        let estimates = FormEstimates::spawn(Vec::new());
        self.set_screen(t, Screen::Form(Box::new(FormScreen { state, estimates, files: Vec::new() })));
    }

    // ---- screens -------------------------------------------------------------------------

    fn start_form(&mut self, t: TabId, main: Option<PathBuf>) {
        let Some(main) = main.or_else(|| pick_audio("Main audio file")) else { return };
        let tags = fretscribe_audio::read_tags(&main);
        let stem = main.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        let (name, from_tags) = project_name(tags.title.as_deref(), tags.album.as_deref(), tags.artist.as_deref(), &stem);
        let mut state = FormState::new(main.clone(), name, from_tags);
        state.set_main_readable(main.is_file());
        state.set_estimating(true);
        let files = state.tracks();
        let estimates = FormEstimates::spawn(files.clone());
        self.set_screen(t, Screen::Form(Box::new(FormScreen { state, estimates, files })));
    }

    fn start_creating(&mut self, t: TabId, v: Validated, main_role: fretscribe_core::TrackRole) {
        let mut ids = vec![(1, v.main_path.clone())];
        ids.extend(v.extra.iter().enumerate().map(|(i, (p, _))| (i as u64 + 2, p.clone())));
        let player = Player::new().ok();
        let q = self.settings.borrow().new_project_ui().spectro_q;
        let rate = player.as_ref().map_or(48_000, Player::output_rate);
        self.set_screen(
            t,
            Screen::Creating(Box::new(Creating {
                job: LoadJob::spawn(ids.clone(), rate, q),
                store: AudioStore::default(),
                form: v,
                main_role,
                ids,
                progress: (0.0, "Reading audio".into()),
                player,
                duration: None,
                analysis: None,
            })),
        );
    }

    /// Follows a creation, whichever tab is shown; it ends in that tab's editor, or back at its home page.
    fn poll_creating(&mut self, t: TabId) {
        let Some(Screen::Creating(c)) = self.tabs.get_mut(t) else { return };
        let mut failed = None;
        for e in c.job.poll(&mut c.store) {
            match e {
                LoadEvent::Progress { fraction, label } => c.progress = (fraction, label),
                LoadEvent::TrackReady { id: 1, duration_sec } => c.duration = Some(duration_sec),
                LoadEvent::TrackFailed { id: 1, error } => failed = Some(error),
                _ => {}
            }
        }
        if let Some(error) = failed {
            self.toast_to(t, Toast::new(format!("Could not read the main audio file: {error}"), true));
            self.set_screen(t, Screen::Home);
            return;
        }
        let (Some(duration), Some(main)) = (c.duration, c.store.tracks.get(&1)) else { return };
        let job = c.analysis.get_or_insert_with(|| {
            let v = &c.form;
            let options = harmony::options(v.tempo, v.time_sig, Vec::new(), PitchRef::new(v.reference_hz).unwrap_or_default());
            jobs::harmony(main.mono.clone(), main.sample_rate, options)
        });
        let analysis = job.poll();
        // A job that ended without a result panicked: the project gets a uniform grid.
        if analysis.is_none() && job.is_running() {
            c.progress.1 = "Analysing measures".into();
            return;
        }
        let Some(Screen::Creating(c)) = self.tabs.get_mut(t).map(|s| std::mem::replace(s, Screen::Home)) else { return };
        let Creating { job, store, form, main_role, ids, player, .. } = *c;
        let notation = form.notation.as_ref().map(|n| (n.file.clone(), n.import.warnings.clone()));
        let Built { mut project, warning } = build_project(&form, duration, analysis.as_ref());
        if let Some(track) = project.tracks.first_mut() {
            track.role = main_role;
        }
        let file = ProjectFile::new(project);
        let extras: Vec<u64> = ids.iter().skip(1).map(|(id, _)| *id).collect();
        self.open_file_with(t, file, None, true, store, Some(NewProject { job: Some(job), sync_ids: extras, player }));
        if let Some(s) = self.session(t) {
            s.run_auto_fit();
        }
        if let Some(warning) = warning {
            self.toast_to(t, Toast::of(warning.to_owned(), kit::ToastKind::Warning));
        }
        if let Some((file, warnings)) = notation {
            self.toast_to(t, Toast::of(format!("Imported {file}"), kit::ToastKind::Success));
            if !warnings.is_empty() {
                self.toast_to(t, Toast::of(format!("Not imported: {}", warnings.join("; ")), kit::ToastKind::Warning));
            }
        }
    }

    fn open_file(&mut self, t: TabId, file: ProjectFile, path: Option<PathBuf>, dirty: bool) {
        self.open_file_with(t, file, path, dirty, AudioStore::default(), None);
    }

    /// Makes the tab an editor of the project; the active tab stays as it is.
    fn open_file_with(&mut self, t: TabId, file: ProjectFile, path: Option<PathBuf>, dirty: bool, store: AudioStore, new: Option<NewProject>) {
        let (fresh, NewProject { job, sync_ids, player }) = (new.is_some(), new.unwrap_or(NewProject { job: None, sync_ids: Vec::new(), player: None }));
        // A project closed a moment ago may still have its state queued.
        self.writer.sync();
        let ui = load_state(&state_path(&self.settings_dir, file.project_id), self.settings.borrow().new_project_ui());
        let mut s = Session::new(file, ui, path.clone(), store, &self.settings, self.luts.clone());
        s.attach_player(player.map_or_else(Player::new, Ok).map_err(|e| self.toast_to(t, Toast::new(format!("No audio output: {e}"), true))).ok());
        s.loads.extend(job);
        if !fresh {
            s.load_project_audio();
        } else {
            s.sync_on_ready = sync_ids;
        }
        let ids = s.infer_missing();
        if !ids.is_empty() {
            s.toast(format!("{} notes cannot be played in this tuning", ids.len()), true);
        }
        s.refresh();
        s.dirty = dirty;
        if dirty {
            s.undo.forget_saved();
        }
        if let Some(p) = &path {
            touch_recent(&self.settings, p, &s);
        }
        self.set_screen(t, Screen::Editor(Box::new(s)));
        self.assign_recovery(t);
    }

    // ---- requests from the editor --------------------------------------------------------

    fn request(&mut self, t: TabId, r: Request) {
        match r {
            Request::AddTrack => self.add_track(t, None),
            Request::Save => self.save(t, false),
            Request::SaveAs => self.save(t, true),
            Request::ExportForm => {
                if let Some(s) = self.session(t).filter(|s| s.export.is_none()) {
                    s.export = Some(ExportForm::new(s));
                }
            }
            Request::Export => self.export(t),
            Request::ImportPick => self.import_into(t, None),
        }
    }

    /// Remembers the windowed size only while the window is normal, so a maximised size never becomes the restore size.
    fn track_window(&mut self, ctx: &Context) {
        let (maximized, fullscreen) = ctx.input(|i| (i.viewport().maximized.unwrap_or(false), i.viewport().fullscreen.unwrap_or(false)));
        let previous = self.window_mode;
        self.window_mode = match (fullscreen, maximized) {
            (true, _) => WindowMode::Fullscreen,
            (_, true) => WindowMode::Maximized,
            _ => WindowMode::Normal,
        };
        if self.window_mode != WindowMode::Normal {
            return;
        }
        // A window created maximised has no windowed geometry of its own: restore the remembered size.
        match self.last_size.filter(|_| previous != WindowMode::Normal) {
            Some((w, h)) => ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(w, h))),
            None => {
                let r = ctx.content_rect();
                self.last_size = Some((r.width(), r.height()));
            }
        }
    }

    fn save(&mut self, t: TabId, as_new: bool) {
        self.save_asking(t, as_new, ask_save_path);
    }

    fn save_asking(&mut self, t: TabId, as_new: bool, ask: impl FnOnce(String) -> Option<PathBuf>) {
        // A project saved to another file takes a copy of the state, so the original's is brought up to date first.
        self.persist(true);
        let kinds = self.kinds();
        let Some(Screen::Editor(s)) = self.tabs.get_mut(t) else { return };
        let Some(path) = save_path(s, as_new, ask) else { return };
        if tabs::holder(&kinds, &path, Some(t)).is_some() {
            s.toast(format!("{} is open in another tab", path.display()), true);
            return;
        }
        let old = s.recovery.clone();
        match s.save_to(&path) {
            Ok(()) => {
                self.writer.discard_recovery(old);
                s.toast_kind(format!("Saved\n{}", path.display()), kit::ToastKind::Success);
                touch_recent(&self.settings, &path, s);
                self.assign_recovery(t);
                self.persist(true);
            }
            Err(e) => s.toast(format!("Save failed: {e}"), true),
        }
    }

    fn export(&mut self, t: TabId) {
        let Some(s) = self.session(t) else { return };
        let Some(form) = s.export.as_ref() else { return };
        match export_dialog(&form.file_name(), form.format, form.options.gp_format).save_file() {
            Some(path) => export_to(s, &path),
            None => {
                if let Some(f) = s.export.as_mut() {
                    f.confirmed = false;
                }
            }
        }
    }

    fn add_track(&mut self, t: TabId, path: Option<PathBuf>) {
        let Some(s) = self.session(t) else { return };
        let Some(path) = path.or_else(|| pick_audio("Add audio track")) else { return };
        let stem = path.file_stem().map_or_else(String::new, |x| x.to_string_lossy().into_owned());
        let role = guess_role(&stem);
        let mut track = Track::new(0, stem, role);
        track.audio_path = Some(path.clone());
        let id = s.edit("Add track", |p| Ok::<_, std::convert::Infallible>(p.add_track(track)));
        if let Some(id) = id {
            s.sync_on_ready.push(id);
            s.load_tracks(vec![(id, path)]);
        }
    }

    // ---- per-frame pieces ----------------------------------------------------------------

    /// Dropped files act on the shown tab.
    fn dropped(&mut self, ctx: &Context) {
        let files: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        let t = self.tabs.active_id();
        for f in files {
            if f.extension().is_some_and(|e| IMPORT_EXTS.contains(&e.to_string_lossy().to_ascii_lowercase().as_str())) {
                match self.tabs.get(t) {
                    Some(Screen::Home) => self.import_home(t, Some(f)),
                    Some(Screen::Editor(_)) => self.import_into(t, Some(f)),
                    _ => {}
                }
                continue;
            }
            match self.tabs.get_mut(t) {
                Some(Screen::Home) => self.start_form(t, Some(f)),
                Some(Screen::Form(fs)) => fs.state.add_track(f),
                Some(Screen::Editor(_)) => self.add_track(t, Some(f)),
                _ => {}
            }
        }
    }

    /// Everything a tab does while out of sight too: loads, estimates, jobs, playback state, autosave.
    fn poll_all(&mut self, ctx: &Context) {
        let active = self.tabs.active_id();
        for t in self.tabs.ids() {
            self.poll_creating(t);
            let Some(screen) = self.tabs.get_mut(t) else { continue };
            match screen {
                Screen::Form(fs) => {
                    for u in fs.estimates.poll() {
                        match u {
                            EstimateUpdate::Bpm(c) => fs.state.set_bpm_candidates(c),
                            EstimateUpdate::Reference(e) => fs.state.set_reference_estimate(e.cents, e.a4_hz, e.confidence),
                            EstimateUpdate::Done | EstimateUpdate::Failed(_) => fs.state.set_estimating(false),
                        }
                    }
                    ctx.request_repaint_after(Duration::from_millis(100));
                }
                Screen::Creating(_) => ctx.request_repaint_after(Duration::from_millis(30)),
                Screen::Editor(s) => {
                    if t != active {
                        s.pause();
                    }
                    let busy = s.poll_player() | s.poll_loads() | s.poll_jobs();
                    if s.poll_performance() {
                        ctx.request_repaint_after(PERFORMANCE_DEBOUNCE);
                    }
                    // A tab out of sight has no frame of its own to wake the app.
                    if busy || t != active {
                        ctx.request_repaint_after(Duration::from_millis(if busy { 16 } else { 250 }));
                    }
                    autosave_if_due(&self.writer, s);
                    take_toasts(self.toasts.entry(t).or_default(), &mut s.toasts);
                }
                Screen::Home => {}
            }
        }
    }

    fn tab_frame(&mut self, ui: &mut egui::Ui, t: TabId) {
        kit::set_scope(t.raw());
        kit::set_modal_rect(ui.ctx(), ui.available_rect_before_wrap());
        kit::set_toast_top(ui.ctx(), ui.available_rect_before_wrap().top());
        let screen = self.tabs.get(t).map(|s| match s {
            Screen::Home => 0,
            Screen::Form(_) => 1,
            Screen::Creating(_) => 2,
            Screen::Editor(_) => 3,
        });
        ui.push_id(t, |ui| match screen {
            Some(0) => self.home_frame(ui, t),
            Some(1) => self.form_frame(ui, t),
            Some(2) => {
                if let Some(Screen::Creating(c)) = self.tabs.get(t) {
                    egui::CentralPanel::default().show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(ui.available_height() / 3.0);
                            ui.label(&c.progress.1);
                            ui.add(egui::ProgressBar::new(c.progress.0).desired_width(360.0));
                        });
                    });
                }
            }
            Some(_) => self.editor_frame(ui, t),
            None => {}
        });
        kit::set_scope(0);
    }

    fn form_frame(&mut self, ui: &mut egui::Ui, t: TabId) {
        let mut action = None;
        let mut role = fretscribe_core::TrackRole::Guitar;
        if let Some(Screen::Form(fs)) = self.tabs.get_mut(t) {
            egui::CentralPanel::default().show(ui, |ui| action = fs.state.show(ui));
            let tracks = fs.state.tracks();
            role = tracks.first().map_or(role, |t| t.1);
            if tracks != fs.files {
                fs.files = tracks.clone();
                fs.state.set_estimating(true);
                fs.estimates.restart(tracks);
            }
        }
        match action {
            Some(FormAction::Cancel) => self.set_screen(t, Screen::Home),
            Some(FormAction::PickMain) => {
                if let (Some(p), Some(Screen::Form(fs))) = (pick_audio("Main audio file"), self.tabs.get_mut(t)) {
                    fs.state.set_main(p);
                }
            }
            Some(FormAction::AddTrackRequested) => {
                if let (Some(p), Some(Screen::Form(fs))) = (pick_audio("Add audio track"), self.tabs.get_mut(t)) {
                    fs.state.add_track(p);
                }
            }
            Some(FormAction::Create(v)) => self.start_creating(t, *v, role),
            None => {}
        }
    }

    fn home_frame(&mut self, ui: &mut egui::Ui, t: TabId) {
        if !self.recover.is_empty() {
            return;
        }
        let mut action = None;
        let settings = self.settings.borrow();
        let fresh = self.home_status.as_ref().is_some_and(|(at, map)| home_status_fresh(at.elapsed(), map, &settings));
        if !fresh {
            let map = settings.recent.iter().map(|r| (r.path.clone(), tile_status(&r.path, &mut self.tile_cache))).collect();
            self.home_status = Some((Instant::now(), map));
        }
        let status = self.home_status.as_ref().map(|(_, m)| m);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(theme::WINDOW_BG)).show(ui, |ui| {
            action = show_home(ui, &settings, status, now);
        });
        drop(settings);
        match action {
            Some(HomeAction::NewProject) => self.start_form(t, None),
            Some(HomeAction::OpenDialog) => self.pick_project(t),
            Some(HomeAction::ImportDialog) => self.import_home(t, None),
            Some(HomeAction::Open(p)) => self.open_path(&p, t),
            Some(HomeAction::RemoveRecent(p)) => {
                self.settings.borrow_mut().remove_recent(&p);
            }
            Some(HomeAction::RevealInFolder(p)) => reveal(&p),
            None => {}
        }
    }

    fn editor_frame(&mut self, ui: &mut egui::Ui, t: TabId) {
        let ctx = &ui.ctx().clone();
        let Some(Screen::Editor(s)) = self.tabs.get_mut(t) else { return };
        let save = keyboard(ctx, s);
        let mut requests = editor::show(ui, s);
        requests.extend(save);
        editor::dialogs(ctx, s);
        if s.export.as_mut().is_some_and(|f| std::mem::take(&mut f.confirmed)) {
            requests.push(Request::Export);
        }
        import_form::show(ctx, s);
        missing_audio_dialog(ctx, s);
        take_toasts(self.toasts.entry(t).or_default(), &mut s.toasts);
        for r in requests {
            self.request(t, r);
        }
    }

    /// The active tab's messages: the button in the corner (not on a home tab), and above it the
    /// latest ones or, when it is on, all of them.
    fn toasts_ui(&mut self, ctx: &Context) {
        let active = self.tabs.active_id();
        let home = matches!(self.tabs.get(active), Some(Screen::Home));
        let toasts = self.toasts.entry(active).or_default();
        toasts.drain(..toasts.len().saturating_sub(TOAST_HISTORY));
        let button = (!home).then(|| kit::toast_button(ctx, &mut self.history_open));
        let live = toasts.iter().position(alive).unwrap_or(toasts.len());
        let shown = if self.history_open && !home { &toasts[..] } else { &toasts[live..] };
        if !shown.is_empty() {
            show_toasts(ctx, shown, button.map_or_else(|| ctx.content_rect().bottom(), |b| b.top()) - 8.0);
        }
        if live < toasts.len() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    /// The window's dialogs and the active tab's lossy-file warning (a hidden tab shows none of its own), toasts.
    fn dialogs(&mut self, ctx: &Context) {
        let active = self.tabs.active_id();
        self.recovery_dialog(ctx);
        if self.session(active).is_some_and(|s| lossy_dialog(ctx, s)) {
            self.save(active, true);
        }
        if self.recover.is_empty() {
            self.lut_dir_dialog(ctx);
        }
        self.confirm_ui(ctx);
        self.toasts_ui(ctx);
    }

    /// Asks what to do with a tab's unsaved changes.
    fn confirm_ui(&mut self, ctx: &Context) {
        let Some(t) = self.confirm else { return };
        let Some(name) = self.session(t).map(|s| s.name()) else {
            self.confirm = None;
            return;
        };
        const BUTTONS: [Btn; 3] = [Btn::cancel(), Btn::new("Discard changes", "trash", Bk::Secondary), Btn::new("Save", "save", Bk::Primary)];
        let (picked, ()) = Modal::new("Unsaved changes", &BUTTONS).show(ctx, "unsaved", |ui| {
            ui.label(format!("{name} has unsaved changes."));
        });
        if let Some(i) = picked {
            self.answer(ctx, t, [Choice::Cancel, Choice::Discard, Choice::Save][i]);
        }
    }

    /// Cancel, or a save that did not happen, stops the closing; else the tab closes and the queue goes on.
    fn answer(&mut self, ctx: &Context, t: TabId, choice: Choice) {
        self.confirm = None;
        if choice == Choice::Save {
            self.save(t, false);
        }
        if choice == Choice::Cancel || self.tabs.get(t).is_some_and(Screen::dirty) && choice == Choice::Save {
            self.closing = None;
            return;
        }
        self.close_tab(ctx, t);
        self.advance_close(ctx);
    }
}

const HOME_STATUS_TTL: Duration = Duration::from_secs(3);

fn home_status_fresh(age: Duration, map: &HashMap<PathBuf, TileStatus>, settings: &Settings) -> bool {
    age < HOME_STATUS_TTL && map.len() == settings.recent.len() && settings.recent.iter().all(|r| map.contains_key(&r.path))
}

/// The tracks of each recent project, kept until its file changes.
type TileCache = HashMap<PathBuf, ((SystemTime, u64), Option<Vec<Track>>)>;

fn tile_status(path: &Path, cache: &mut TileCache) -> TileStatus {
    let Ok(stamp) = std::fs::metadata(path).and_then(|m| Ok((m.modified()?, m.len()))) else { return TileStatus::MissingProject };
    if cache.get(path).is_none_or(|c| c.0 != stamp) {
        cache.insert(path.to_owned(), (stamp, load_project(path).ok().map(|f| f.project.tracks)));
    }
    match &cache[path].1 {
        None => TileStatus::MissingProject,
        Some(tracks) if tracks.iter().all(|t| !paths::has_audio(t) || paths::resolve_audio(Some(path), t).is_some()) => TileStatus::Ok,
        Some(_) => TileStatus::MissingAudio,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Choice {
    Save,
    Discard,
    Cancel,
}

/// Where saving writes: the project's file, or what `ask` returns when given the suggested file name.
fn save_path(s: &Session, as_new: bool, ask: impl FnOnce(String) -> Option<PathBuf>) -> Option<PathBuf> {
    s.save_target(as_new).or_else(|| ask(format!("{}.{PROJECT_EXT}", s.suggested_name())).map(|p| p.with_extension(PROJECT_EXT)))
}

fn export_dialog(name: &str, format: fretscribe_export::Format, gp: fretscribe_export::GpFormat) -> rfd::FileDialog {
    rfd::FileDialog::new().set_title("Export").set_file_name(name).add_filter(format.label(), &[format.extension(gp)])
}

fn ask_save_path(name: String) -> Option<PathBuf> {
    project_dialog().set_file_name(name).save_file()
}

/// Warns that the open file has unsupported content; true when Save As was chosen.
fn lossy_dialog(ctx: &Context, s: &mut Session) -> bool {
    if !s.lossy_warning {
        return false;
    }
    const BUTTONS: [Btn; 2] = [Btn::new("Continue without saving", "chevron-right", Bk::Secondary), Btn::new("Save As\u{2026} (recommended)", "save-as", Bk::Primary)];
    let (picked, ()) = Modal::new("Unsupported content", &BUTTONS).show(ctx, "lossy", |ui| {
        ui.label("This file has content that this version of FretScribe does not support. It was ignored, and saving over the original would lose it.");
    });
    s.lossy_warning = picked.is_none();
    picked == Some(1)
}

fn touch_recent(settings: &SharedSettings, path: &Path, s: &Session) {
    let thumbnail = s.store.tracks.get(&s.project.source_track).map(|t| mono_peaks_thumbnail(&t.mono, 64));
    let old = settings.borrow().recent.iter().find(|r| r.path == path).and_then(|r| r.thumbnail.clone());
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    settings.borrow_mut().push_recent(RecentProject { path: path.to_owned(), name: s.name(), last_opened_unix: now, thumbnail: thumbnail.or(old) });
}

/// Hands the writer the project's recovery copy when its policy says so, with the file it came from.
fn autosave_if_due(writer: &Writer, s: &mut Session) {
    let secs = s.last_autosave.elapsed().as_secs_f64();
    if !s.autosave_policy().should_autosave(s.dirty, secs, s.edits_since_autosave) {
        return;
    }
    writer.autosave(s.recovery.clone(), s.snapshot());
    if let Some(p) = &s.path {
        writer.write(origin_path(&s.recovery), p.display().to_string().into_bytes());
    }
    s.last_autosave = Instant::now();
    s.edits_since_autosave = 0;
}

fn pick_audio(title: &str) -> Option<PathBuf> {
    rfd::FileDialog::new().set_title(title).add_filter("Audio", &AUDIO_EXTS).pick_file()
}

fn project_dialog() -> rfd::FileDialog {
    rfd::FileDialog::new().add_filter("FretScribe project", &[PROJECT_EXT])
}

fn reveal(path: &Path) {
    #[cfg(target_os = "windows")]
    let mut command = std::process::Command::new("explorer");
    #[cfg(target_os = "windows")]
    command.arg("/select,").arg(path);
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(target_os = "macos")]
    command.arg("-R").arg(path);
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = std::process::Command::new("xdg-open");
    #[cfg(all(unix, not(target_os = "macos")))]
    command.arg(path.parent().unwrap_or(path));
    let _ = command.spawn();
}

fn keyboard(ctx: &Context, s: &mut Session) -> Option<Request> {
    use egui::{Key, Modifiers as M};
    // Shortcuts that work everywhere; the shifted one first, as `consume_key` ignores extra Shift.
    let request = ctx.input_mut(|i| {
        [(M::COMMAND | M::SHIFT, Key::S, Request::SaveAs), (M::COMMAND, Key::S, Request::Save), (M::COMMAND, Key::T, Request::AddTrack)]
            .into_iter()
            .find_map(|(m, k, r)| i.consume_key(m, k).then_some(r))
    });
    if kit::typing(ctx) {
        return request;
    }
    // Transport keys are taken before the widgets see them, so a focused button does not turn Space into a click;
    // dialogs and popups keep their keys.
    let modal = kit::any_open(ctx) || egui::Popup::is_any_open(ctx) || kit::modal_shown(ctx);
    // Alt+Space opens the window's menu on Windows: swallowed here, so that nothing else takes it for Space.
    if !modal && !ctx.input_mut(|i| i.consume_key(M::ALT, Key::Space)) {
        let play = ctx.input_mut(|i| [(M::COMMAND, Some(true)), (M::SHIFT, Some(false)), (M::NONE, None)].into_iter().find_map(|(m, looped)| i.consume_key(m, Key::Space).then_some(looped)));
        match play {
            Some(Some(looped)) => s.play_selection(looped),
            Some(None) => s.toggle_play(),
            None => {}
        }
    }
    if !modal {
        // Not during a drag, which Esc cancels.
        let leave = s.edit_measures && ctx.input(|i| !i.pointer.any_down()) && ctx.input_mut(|i| i.consume_key(M::NONE, Key::Escape));
        let toggle = ctx.input(|i| s.keymap.action_for(i) == Some(NoteAction::EditMeasures));
        if leave || toggle {
            s.edit_measures = !s.edit_measures;
        }
    }
    let (undo, redo) = ctx.input(|i| {
        let cmd = i.modifiers.command;
        (cmd && i.key_pressed(egui::Key::Z) && !i.modifiers.shift, cmd && (i.key_pressed(egui::Key::Y) || (i.key_pressed(egui::Key::Z) && i.modifiers.shift)))
    });
    if undo {
        s.undo_redo(false);
    } else if redo {
        s.undo_redo(true);
    }
    request
}

/// "Locate audio file..." for every track whose file cannot be found.
fn missing_audio_dialog(ctx: &Context, s: &mut Session) {
    let missing = s.missing_audio();
    if missing.is_empty() {
        return;
    }
    let mut located = None;
    Modal::new("Locate audio file...", &[]).blocking(false).width(520.0).show(ctx, "missing_audio", |ui| {
        for (id, path) in &missing {
            ui.horizontal(|ui| {
                ui.label(s.project.track(*id).map_or("track", |t| t.name.as_str()));
                ui.label(egui::RichText::new(path.display().to_string()).family(theme::mono()));
                if kit::button(ui, "Locate...", Some("import"), Bk::Secondary).clicked() {
                    located = pick_audio("Locate audio file").map(|p| (*id, p));
                }
            });
        }
    });
    if let Some((id, path)) = located {
        if let Some(t) = s.project.tracks.iter_mut().find(|t| t.id == id) {
            t.audio_path = Some(path.clone());
            t.audio_rel_path = None;
        }
        s.dirty = true;
        s.undo.forget_saved();
        s.load_tracks(vec![(id, path)]);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        self.track_window(ctx);
        let labels: Vec<(TabId, String, String, bool)> = self
            .tabs
            .iter()
            .map(|(id, s)| {
                let (title, tip) = s.labels();
                (id, title, tip, s.dirty())
            })
            .collect();
        let items: Vec<TabItem> = labels.iter().map(|(id, title, tooltip, unsaved)| TabItem { id: *id, title, tooltip, unsaved: *unsaved }).collect();
        let events = title_bar::show(ui, APP_NAME, &items, self.tabs.active_id());
        self.tab_events(ctx, events);
        self.dropped(ctx);
        self.serve_launches(ctx);
        if !self.dialog_open() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::O)) {
            self.pick_project(self.tabs.active_id());
        }
        self.poll_all(ctx);
        let active = self.tabs.active_id();
        if self.shown != Some(active) {
            // Nothing of the tab left behind stays open or focused in the next one.
            kit::close_all(ctx);
            ctx.memory_mut(|m| m.focused().into_iter().for_each(|id| m.surrender_focus(id)));
            self.shown = Some(active);
        }
        self.tab_frame(ui, active);
        while let Some(e) = self.writer.try_recv_error() {
            self.toast(e, true);
        }
        self.dialogs(ctx);
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            let dirty: Vec<TabId> = self.tabs.iter().filter(|(_, s)| s.dirty()).map(|t| t.0).collect();
            if !dirty.is_empty() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                if self.closing.is_none() {
                    self.request_close(ctx, dirty, true);
                }
            }
        }
        {
            let mut settings = self.settings.borrow_mut();
            settings.window_size = self.last_size.or(settings.window_size);
            settings.window_mode = self.window_mode;
        }
        if let Some(wait) = self.persist(false) {
            ctx.request_repaint_after(wait);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        for t in self.tabs.ids() {
            self.finish_tab(t);
        }
        self.writer.sync();
        let _ = autosave::mark_clean_exit(&self.settings_dir);
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/app/app.rs"]
mod tests;

/// The toast stack, bottom right; returns its rect.
pub(crate) fn show_toasts(ctx: &Context, toasts: &[Toast], bottom: f32) -> egui::Rect {
    let views: Vec<kit::ToastView> = toasts.iter().map(|t| kit::ToastView { text: &t.text, kind: t.kind, action: None }).collect();
    kit::toasts(ctx, &views, bottom).0
}

fn alive(t: &Toast) -> bool {
    t.born.elapsed().as_secs_f32() < TOAST_SECS
}

/// A note action's message takes the place of the one left for the same notes (and restarts its time) instead of stacking.
fn take_toasts(shown: &mut Vec<Toast>, from: &mut Vec<Toast>) {
    for t in from.drain(..) {
        match shown.iter_mut().find(|k| t.action.is_some() && k.action == t.action && alive(k)) {
            Some(old) => *old = t,
            None => shown.push(t),
        }
    }
}
