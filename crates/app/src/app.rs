//! The eframe application: screen state machine (home, new project form, creating, editor), file
//! dialogs, settings, autosave and recovery.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui::{self, Context};
use fretscribe_audio::Player;
use fretscribe_core::{load_autosave, load_project, ProjectFile, Track, UiState, Uuid};
use fretscribe_ui::theme;

use crate::autosave::{self, autosave_path, decide_recovery, Recovery};
use crate::editor;
use crate::form::{build_project, guess_role, project_name, Validated};
use crate::form_ui::{FormAction, FormState};
use crate::home::{show_home, HomeAction, TileStatus};
use crate::jobs::{mono_peaks_thumbnail, EstimateUpdate, FormEstimates};
use crate::loader::{LoadEvent, LoadJob};
use crate::luts::{create_lut_dir, lut_dir, LutSet};
use crate::paths;
use crate::session::{Session, Toast, PERFORMANCE_DEBOUNCE};
use crate::settings::{load_state, settings_dir, state_path, RecentProject, Settings, SharedSettings, WindowMode};
use crate::store::AudioStore;
use crate::writer::{Throttle, Writer};
use crate::Request;

const PROJECT_EXT: &str = "fretscribe";
const AUDIO_EXTS: [&str; 7] = ["mp3", "wav", "flac", "ogg", "m4a", "aac", "aiff"];
const TOAST_SECS: f32 = 6.0;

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

enum Confirm {
    Leave(Next),
    Close,
}

#[derive(Clone)]
enum Next {
    Home,
    Open(PathBuf),
}

struct Recover {
    file: ProjectFile,
    autosave: PathBuf,
    saved_path: Option<PathBuf>,
}

pub struct App {
    screen: Screen,
    settings: SharedSettings,
    settings_path: PathBuf,
    /// When the settings file is due; `None` when it must not be overwritten.
    settings_file: Option<Throttle<Settings>>,
    settings_dir: PathBuf,
    luts: LutSet,
    /// The palette folder to offer creating, when none was found.
    missing_lut_dir: Option<PathBuf>,
    writer: Writer,
    toasts: Vec<Toast>,
    confirm: Option<Confirm>,
    recover: Vec<Recover>,
    title: String,
    allow_close: bool,
    last_size: Option<(f32, f32)>,
    window_mode: WindowMode,
    home_status: Option<(Instant, HashMap<PathBuf, TileStatus>)>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, open: Option<PathBuf>) -> Self {
        let dir = settings_dir().unwrap_or_else(|| PathBuf::from("."));
        let settings_path = dir.join("settings.json");
        let (settings, problem) = Settings::load(&settings_path);
        if let Some([r, g, b]) = settings.accent {
            theme::set_accent(egui::Color32::from_rgb(r, g, b));
        }
        theme::install_fonts(&cc.egui_ctx);
        fretscribe_ui::kit::install(&cc.egui_ctx);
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
            screen: Screen::Home,
            settings: Rc::new(RefCell::new(settings)),
            settings_path,
            settings_dir: dir,
            luts,
            missing_lut_dir: found_lut_dir.is_none().then(|| exe_dir.join("LUT")),
            writer: Writer::spawn(),
            toasts: problem.map(|p| Toast::new(p.message, true)).into_iter().collect(),
            confirm: None,
            recover: Vec::new(),
            title: String::new(),
            allow_close: false,
            last_size: None,
            window_mode: WindowMode::default(),
            home_status: None,
        };
        let (size, mode) = (app.settings.borrow().window_size, app.settings.borrow().window_mode);
        (app.last_size, app.window_mode) = (size, mode);
        if !clean {
            app.find_recoveries();
        }
        if app.recover.is_empty() {
            let target = open.or_else(|| {
                let settings = app.settings.borrow();
                settings.open_last_project_on_start.then(|| settings.recent.first().map(|r| r.path.clone())).flatten()
            });
            if let Some(path) = target.filter(|p| p.exists()) {
                app.open_project(&path);
            }
        }
        app
    }

    fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.toasts.push(Toast::new(text, error));
    }

    /// Hands the writer whatever changed in the open project's state and in the settings; returns
    /// how long a change still held back has to wait.
    fn persist(&mut self, flush: bool) -> Option<Duration> {
        let now = Instant::now();
        let mut waits = Vec::new();
        if let Screen::Editor(s) = &mut self.screen {
            match s.due_state(now, flush) {
                Ok(Some(bytes)) => self.writer.write(state_path(&self.settings_dir, s.project_id), bytes),
                Ok(None) => {}
                Err(wait) => waits.push(wait),
            }
        }
        if let Some(file) = &mut self.settings_file {
            match file.due(&self.settings.borrow(), now, flush) {
                Ok(Some(bytes)) => self.writer.write(self.settings_path.clone(), bytes),
                Ok(None) => {}
                Err(wait) => waits.push(wait),
            }
        }
        waits.into_iter().min()
    }

    /// Removes the state of a project that is discarded without ever having had a file.
    fn discard_state(&self, project_id: Uuid) {
        self.writer.remove(state_path(&self.settings_dir, project_id));
    }

    // ---- recovery ------------------------------------------------------------------------

    fn find_recoveries(&mut self) {
        let Ok(entries) = std::fs::read_dir(self.settings_dir.join("autosave")) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|e| e != "autosave") {
                continue;
            }
            let Ok(Some(file)) = load_autosave(&path) else { continue };
            let recent: Vec<PathBuf> = self.settings.borrow().recent.iter().map(|r| r.path.clone()).collect();
            let original = recent.into_iter().find_map(|p| load_project(&p).ok().filter(|f| f.project_id == file.project_id).map(|f| (p, f.lossy)));
            let mut file = file;
            // This app's recovery copy of a lossy project reads whole: the original still needs protecting.
            file.lossy |= original.as_ref().is_some_and(|o| o.1);
            let saved = original.map(|o| o.0);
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
        let mut choice = None;
        fretscribe_ui::theme::dialog(ctx, "Recovered work").resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.label(format!("FretScribe did not close properly. A newer recovery copy of {name} exists."));
            ui.horizontal(|ui| {
                if ui.button("Restore recovered version").clicked() {
                    choice = Some(0);
                }
                if r.saved_path.is_some() && ui.button("Open the saved version").clicked() {
                    choice = Some(1);
                }
                if ui.button("Discard").clicked() {
                    choice = Some(2);
                }
            });
        });
        let Some(choice) = choice else { return };
        let r = self.recover.remove(0);
        match choice {
            0 => self.open_file(r.file, r.saved_path, true),
            1 => {
                if let Some(p) = &r.saved_path {
                    self.open_project(p);
                }
                self.writer.discard_autosave(r.autosave);
            }
            _ => {
                let id = r.file.project_id;
                if r.saved_path.is_none() && !load_state(&state_path(&self.settings_dir, id), UiState::default()).ever_saved {
                    self.discard_state(id);
                }
                self.writer.discard_autosave(r.autosave);
            }
        }
    }

    // ---- palette folder ------------------------------------------------------------------

    fn lut_dir_dialog(&mut self, ctx: &Context) {
        let Some(dir) = &self.missing_lut_dir else { return };
        let mut choice = None;
        fretscribe_ui::theme::dialog(ctx, "Colour map folder").resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.label("The LUT folder is missing. Create it with the built-in colour maps as templates?");
            ui.label(egui::RichText::new(dir.display().to_string()).family(theme::mono()));
            ui.horizontal(|ui| {
                if ui.button("Create").clicked() {
                    choice = Some(true);
                }
                if ui.button("Not now").clicked() {
                    choice = Some(false);
                }
            });
        });
        let Some(create) = choice else { return };
        let Some(dir) = self.missing_lut_dir.take().filter(|_| create) else { return };
        if let Err(e) = create_lut_dir(&dir) {
            self.toast(format!("Could not create {}: {e}", dir.display()), true);
            return;
        }
        self.luts = LutSet::scan(Some(&dir));
        if let Screen::Editor(s) = &mut self.screen {
            s.luts = self.luts.clone();
        }
    }

    // ---- screens -------------------------------------------------------------------------

    fn go(&mut self, next: Next) {
        if matches!(&self.screen, Screen::Editor(s) if s.dirty) {
            self.confirm = Some(Confirm::Leave(next));
            return;
        }
        self.enter(next);
    }

    fn enter(&mut self, next: Next) {
        self.finish_session();
        match next {
            Next::Home => self.screen = Screen::Home,
            Next::Open(path) => self.open_project(&path),
        }
    }

    /// What closing a project, saved or discarded, leaves on disk: its state and the settings
    /// flushed, its recovery copy removed.
    fn finish_session(&mut self) {
        self.persist(true);
        if !matches!(self.screen, Screen::Editor(_)) {
            return;
        }
        if let Screen::Editor(mut s) = std::mem::replace(&mut self.screen, Screen::Home) {
            let id = s.project_id;
            let unsaved = !s.state().ever_saved;
            self.writer.discard_autosave(autosave_path(&self.settings_dir, id));
            if unsaved {
                self.discard_state(id);
            }
        }
    }

    fn start_form(&mut self, main: Option<PathBuf>) {
        let main = main.or_else(|| pick_audio("Main audio file"));
        let Some(main) = main else {
            self.screen = Screen::Home;
            return;
        };
        let tags = fretscribe_audio::read_tags(&main);
        let stem = main.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        let (name, from_tags) = project_name(tags.title.as_deref(), tags.album.as_deref(), tags.artist.as_deref(), &stem);
        let mut state = FormState::new(main.clone(), name, from_tags);
        state.set_main_readable(main.is_file());
        state.set_estimating(true);
        let files = state.tracks();
        let estimates = FormEstimates::spawn(files.clone());
        self.screen = Screen::Form(Box::new(FormScreen { state, estimates, files }));
    }

    fn start_creating(&mut self, v: Validated, main_role: fretscribe_core::TrackRole) {
        let mut ids = vec![(1, v.main_path.clone())];
        ids.extend(v.extra.iter().enumerate().map(|(i, (p, _))| (i as u64 + 2, p.clone())));
        let player = Player::new().ok();
        let q = self.settings.borrow().new_project_ui().spectro_q;
        let rate = player.as_ref().map_or(48_000, Player::output_rate);
        self.screen = Screen::Creating(Box::new(Creating {
            job: LoadJob::spawn(ids.clone(), rate, q),
            store: AudioStore::default(),
            form: v,
            main_role,
            ids,
            progress: (0.0, "Reading audio".into()),
            player,
        }));
    }

    fn poll_creating(&mut self, ctx: &Context) {
        let Screen::Creating(c) = &mut self.screen else { return };
        let mut duration = None;
        let mut failed = None;
        for e in c.job.poll(&mut c.store) {
            match e {
                LoadEvent::Progress { fraction, label } => c.progress = (fraction, label),
                LoadEvent::TrackReady { id: 1, duration_sec } => duration = Some(duration_sec),
                LoadEvent::TrackFailed { id: 1, error } => failed = Some(error),
                _ => {}
            }
        }
        ctx.request_repaint_after(Duration::from_millis(30));
        if let Some(error) = failed {
            self.toast(format!("Could not read the main audio file: {error}"), true);
            self.screen = Screen::Home;
            return;
        }
        let Some(duration) = duration else { return };
        let Screen::Creating(c) = std::mem::replace(&mut self.screen, Screen::Home) else { return };
        let Creating { job, store, form, main_role, ids, player, .. } = *c;
        let mut project = build_project(&form, duration);
        if let Some(t) = project.tracks.first_mut() {
            t.role = main_role;
        }
        let file = ProjectFile::new(project);
        let extras: Vec<u64> = ids.iter().skip(1).map(|(id, _)| *id).collect();
        self.open_file_with(file, None, true, store, Some(NewProject { job: Some(job), sync_ids: extras, player }));
    }

    fn open_project(&mut self, path: &Path) {
        match load_project(path) {
            Ok(file) => self.open_file(file, Some(path.to_owned()), false),
            Err(e) => {
                self.toast(format!("Could not open {}: {e}", path.display()), true);
                self.screen = Screen::Home;
            }
        }
    }

    fn open_file(&mut self, file: ProjectFile, path: Option<PathBuf>, dirty: bool) {
        self.open_file_with(file, path, dirty, AudioStore::default(), None);
    }

    fn open_file_with(&mut self, file: ProjectFile, path: Option<PathBuf>, dirty: bool, store: AudioStore, new: Option<NewProject>) {
        let (fresh, NewProject { job, sync_ids, player }) = (new.is_some(), new.unwrap_or(NewProject { job: None, sync_ids: Vec::new(), player: None }));
        // A project closed a moment ago may still have its state queued.
        self.writer.sync();
        let ui = load_state(&state_path(&self.settings_dir, file.project_id), self.settings.borrow().new_project_ui());
        let mut s = Session::new(file, ui, path.clone(), store, &self.settings, self.luts.clone());
        s.attach_player(player.map_or_else(Player::new, Ok).map_err(|e| self.toast(format!("No audio output: {e}"), true)).ok());
        s.loads.extend(job);
        if !fresh {
            s.load_project_audio();
        } else {
            s.sync_on_ready = sync_ids;
        }
        let ids = s.infer_all();
        if !ids.is_empty() {
            s.toast(format!("{} notes cannot be played in this tuning", ids.len()), true);
        }
        s.refresh();
        s.dirty = dirty;
        if let Some(p) = &path {
            self.touch_recent(p, &s);
        }
        self.screen = Screen::Editor(Box::new(s));
    }

    fn touch_recent(&mut self, path: &Path, s: &Session) {
        let thumbnail = s.store.tracks.get(&s.project.source_track).map(|t| mono_peaks_thumbnail(&t.mono, 64));
        let old = self.settings.borrow().recent.iter().find(|r| r.path == path).and_then(|r| r.thumbnail.clone());
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        self.settings.borrow_mut().push_recent(RecentProject { path: path.to_owned(), name: s.name(), last_opened_unix: now, thumbnail: thumbnail.or(old) });
        self.persist(true);
    }

    // ---- requests from the editor --------------------------------------------------------

    fn request(&mut self, r: Request) {
        match r {
            Request::Home => self.go(Next::Home),
            Request::AddTrack => self.add_track(None),
            Request::Open => self.pick_project(),
            Request::Save => self.save(false),
            Request::SaveAs => self.save(true),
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

    fn pick_project(&mut self) {
        if let Some(p) = project_dialog().pick_file() {
            self.go(Next::Open(p));
        }
    }

    fn save(&mut self, as_new: bool) {
        self.save_asking(as_new, ask_save_path);
    }

    fn save_asking(&mut self, as_new: bool, ask: impl FnOnce(String) -> Option<PathBuf>) {
        // A project saved to another file takes a copy of the state, so the original's is brought up to date first.
        self.persist(true);
        let Screen::Editor(s) = &mut self.screen else { return };
        let Some(path) = save_path(s, as_new, ask) else { return };
        let old_id = s.project_id;
        match s.save_to(&path) {
            Ok(()) => {
                self.writer.discard_autosave(autosave_path(&self.settings_dir, old_id));
                s.toast(format!("Saved {}", path.display()), false);
                let Screen::Editor(s) = std::mem::replace(&mut self.screen, Screen::Home) else { return };
                self.touch_recent(&path, &s);
                self.screen = Screen::Editor(s);
                self.persist(true);
            }
            Err(e) => s.toast(format!("Save failed: {e}"), true),
        }
    }

    fn add_track(&mut self, path: Option<PathBuf>) {
        let Screen::Editor(s) = &mut self.screen else { return };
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

    fn dropped(&mut self, ctx: &Context) {
        let files: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        for f in files {
            match &mut self.screen {
                Screen::Home => self.start_form(Some(f)),
                Screen::Form(fs) => fs.state.add_track(f),
                Screen::Editor(_) => self.add_track(Some(f)),
                Screen::Creating(_) => {}
            }
        }
    }

    fn form_frame(&mut self, ui: &mut egui::Ui) {
        let ctx = &ui.ctx().clone();
        let mut action = None;
        if let Screen::Form(fs) = &mut self.screen {
            for u in fs.estimates.poll() {
                match u {
                    EstimateUpdate::Bpm(c) => fs.state.set_bpm_candidates(c),
                    EstimateUpdate::Reference(e) => fs.state.set_reference_estimate(e.cents, e.a4_hz, e.confidence),
                    EstimateUpdate::Done | EstimateUpdate::Failed(_) => fs.state.set_estimating(false),
                    EstimateUpdate::Duration { .. } => {}
                }
            }
            egui::CentralPanel::default().show(ui, |ui| action = fs.state.show(ui));
            let tracks = fs.state.tracks();
            if tracks != fs.files {
                fs.files = tracks.clone();
                fs.state.set_estimating(true);
                fs.estimates.restart(tracks);
            }
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        match action {
            Some(FormAction::Cancel) => self.screen = Screen::Home,
            Some(FormAction::AddTrackRequested) => {
                if let Some(p) = pick_audio("Add audio track") {
                    if let Screen::Form(fs) = &mut self.screen {
                        fs.state.add_track(p);
                    }
                }
            }
            Some(FormAction::Create(v)) => {
                let role = match &self.screen {
                    Screen::Form(fs) => fs.state.tracks().first().map_or(fretscribe_core::TrackRole::Guitar, |t| t.1),
                    _ => fretscribe_core::TrackRole::Guitar,
                };
                self.start_creating(v, role);
            }
            None => {}
        }
    }

    fn home_frame(&mut self, ui: &mut egui::Ui) {
        let mut action = None;
        let settings = self.settings.borrow();
        let fresh = self.home_status.as_ref().is_some_and(|(at, map)| home_status_fresh(at.elapsed(), map, &settings));
        if !fresh {
            let map = settings.recent.iter().map(|r| (r.path.clone(), tile_status(&r.path))).collect();
            self.home_status = Some((Instant::now(), map));
        }
        let status = self.home_status.as_ref().map(|(_, m)| m);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(theme::WINDOW_BG)).show(ui, |ui| {
            action = show_home(ui, &settings, status, now);
        });
        drop(settings);
        match action {
            Some(HomeAction::NewProject) => self.start_form(None),
            Some(HomeAction::OpenDialog) => self.pick_project(),
            Some(HomeAction::Open(p)) => self.open_project(&p),
            Some(HomeAction::RemoveRecent(p)) => {
                self.settings.borrow_mut().remove_recent(&p);
            }
            Some(HomeAction::RevealInFolder(p)) => reveal(&p),
            None => {}
        }
    }

    fn editor_frame(&mut self, ui: &mut egui::Ui) {
        let ctx = &ui.ctx().clone();
        let Screen::Editor(s) = &mut self.screen else { return };
        let playing = s.poll_player();
        let loading = s.poll_loads();
        let jobs = s.poll_jobs();
        if s.poll_performance() {
            ctx.request_repaint_after(PERFORMANCE_DEBOUNCE);
        }
        let save = keyboard(ctx, s);
        let mut requests = editor::show(ui, s);
        requests.extend(save);
        editor::dialogs(ctx, s);
        missing_audio_dialog(ctx, s);
        if playing || loading || jobs {
            ctx.request_repaint();
        }
        let secs = s.last_autosave.elapsed().as_secs_f64();
        if s.autosave_policy().should_autosave(s.dirty, secs, s.edits_since_autosave) {
            let file = s.snapshot();
            self.writer.autosave(autosave_path(&self.settings_dir, s.project_id), file);
            s.last_autosave = Instant::now();
            s.edits_since_autosave = 0;
        }
        self.toasts.append(&mut s.toasts);
        for r in requests {
            self.request(r);
        }
    }

    fn toasts_ui(&mut self, ctx: &Context) {
        self.toasts.retain(|t| t.born.elapsed().as_secs_f32() < TOAST_SECS);
        if self.toasts.is_empty() {
            return;
        }
        egui::Area::new(egui::Id::unique("toasts")).anchor(egui::Align2::RIGHT_BOTTOM, [-12.0, -12.0]).order(egui::Order::Tooltip).show(ctx, |ui| {
            for t in &self.toasts {
                egui::Frame::popup(ui.style()).fill(theme::PANEL_BG).show(ui, |ui| {
                    ui.colored_label(if t.error { theme::ERROR } else { theme::TEXT }, &t.text);
                });
            }
        });
        ctx.request_repaint_after(Duration::from_millis(250));
    }

    fn confirm_ui(&mut self, ctx: &Context) {
        if self.confirm.is_none() {
            return;
        }
        let mut choice = None;
        fretscribe_ui::theme::dialog(ctx, "Unsaved changes").resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.label("The project has unsaved changes.");
            ui.horizontal(|ui| {
                for (label, c) in [("Save", Choice::Save), ("Discard changes", Choice::Discard), ("Cancel", Choice::Cancel)] {
                    if ui.button(label).clicked() {
                        choice = Some(c);
                    }
                }
            });
        });
        let Some(choice) = choice else { return };
        let confirm = self.confirm.take();
        if choice == Choice::Cancel {
            return;
        }
        if choice == Choice::Save {
            self.save(false);
            if matches!(&self.screen, Screen::Editor(s) if s.dirty) {
                return;
            }
        }
        match confirm {
            Some(Confirm::Leave(next)) => {
                if let Screen::Editor(s) = &mut self.screen {
                    s.dirty = false;
                }
                self.enter(next);
            }
            Some(Confirm::Close) => {
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            None => {}
        }
    }

    fn update_title(&mut self, ctx: &Context) {
        let title = match &self.screen {
            Screen::Editor(s) => format!("{}{} - FretScribe", s.name(), if s.dirty { " *" } else { "" }),
            _ => "FretScribe".to_owned(),
        };
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }
}

const HOME_STATUS_TTL: Duration = Duration::from_secs(3);

fn home_status_fresh(age: Duration, map: &HashMap<PathBuf, TileStatus>, settings: &Settings) -> bool {
    age < HOME_STATUS_TTL && map.len() == settings.recent.len() && settings.recent.iter().all(|r| map.contains_key(&r.path))
}

fn tile_status(path: &Path) -> TileStatus {
    if !path.exists() {
        return TileStatus::MissingProject;
    }
    match load_project(path) {
        Err(_) => TileStatus::MissingProject,
        Ok(f) => {
            if f.project.tracks.iter().all(|t| paths::resolve_audio(Some(path), t).is_some()) { TileStatus::Ok } else { TileStatus::MissingAudio }
        }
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

fn ask_save_path(name: String) -> Option<PathBuf> {
    project_dialog().set_file_name(name).save_file()
}

/// Warns that the open file has unsupported content; true when Save As was chosen.
fn lossy_dialog(ctx: &Context, s: &mut Session) -> bool {
    if !s.lossy_warning {
        return false;
    }
    let (mut save_as, mut carry_on) = (false, false);
    theme::dialog(ctx, "Unsupported content").resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
        ui.label("This file has content that this version of FretScribe does not support. It was ignored, and saving over the original would lose it.");
        ui.horizontal(|ui| {
            let default = ui.add(egui::Button::new("Save As\u{2026} (recommended)").stroke(egui::Stroke::new(1.0_f32, theme::accent())));
            if ui.memory(|m| m.focused().is_none()) {
                default.request_focus();
            }
            save_as = default.clicked();
            carry_on = ui.button("Continue without saving").clicked();
        });
    });
    s.lossy_warning = !(save_as || carry_on);
    save_as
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
        [(M::COMMAND | M::SHIFT, Key::S, Request::SaveAs), (M::COMMAND, Key::S, Request::Save), (M::COMMAND, Key::T, Request::AddTrack), (M::COMMAND, Key::O, Request::Open)]
            .into_iter()
            .find_map(|(m, k, r)| i.consume_key(m, k).then_some(r))
    });
    if fretscribe_ui::kit::typing(ctx) {
        return request;
    }
    // Transport keys are taken before the widgets see them, so a focused button does not turn Space into a click;
    // dialogs and popups keep their keys.
    let modal = egui::Popup::is_any_open(ctx) || ctx.memory(|m| m.areas().visible_layer_ids().iter().any(|l| l.order == egui::Order::Middle));
    if !modal {
        let play = ctx.input_mut(|i| {
            [(M::COMMAND, Some(true)), (M::SHIFT, Some(false)), (M::NONE, None)].into_iter().find_map(|(m, looped)| i.consume_key(m, Key::Space).then_some(looped))
        });
        match play {
            Some(Some(looped)) => s.play_selection(looped),
            Some(None) => s.toggle_play(),
            None => {}
        }
    }
    let (undo, redo) = ctx.input(|i| {
        let cmd = i.modifiers.command;
        (
            cmd && i.key_pressed(egui::Key::Z) && !i.modifiers.shift,
            cmd && (i.key_pressed(egui::Key::Y) || (i.key_pressed(egui::Key::Z) && i.modifiers.shift)),
        )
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
    fretscribe_ui::theme::dialog(ctx, "Locate audio file...").anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
        for (id, path) in &missing {
            ui.horizontal(|ui| {
                ui.label(s.project.track(*id).map_or("track", |t| t.name.as_str()));
                ui.label(egui::RichText::new(path.display().to_string()).family(theme::mono()));
                if ui.button("Locate...").clicked() {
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
        s.load_tracks(vec![(id, path)]);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        self.track_window(ctx);
        self.dropped(ctx);
        self.poll_creating(ctx);
        if matches!(self.screen, Screen::Creating(_)) {
            egui::CentralPanel::default().show(ui, |ui| {
                if let Screen::Creating(c) = &self.screen {
                    ui.vertical_centered(|ui| {
                        ui.add_space(ui.available_height() / 3.0);
                        ui.label(&c.progress.1);
                        ui.add(egui::ProgressBar::new(c.progress.0).desired_width(360.0));
                    });
                }
            });
        } else if matches!(self.screen, Screen::Home) {
            if self.recover.is_empty() {
                self.home_frame(ui);
            }
        } else if matches!(self.screen, Screen::Form(_)) {
            self.form_frame(ui);
        } else {
            self.editor_frame(ui);
        }
        while let Some(e) = self.writer.try_recv_error() {
            self.toast(e, true);
        }
        self.recovery_dialog(ctx);
        let save_as = match &mut self.screen {
            Screen::Editor(s) => lossy_dialog(ctx, s),
            _ => false,
        };
        if save_as {
            self.save(true);
        }
        if self.recover.is_empty() {
            self.lut_dir_dialog(ctx);
        }
        self.confirm_ui(ctx);
        self.toasts_ui(ctx);
        self.update_title(ctx);
        let dirty = matches!(&self.screen, Screen::Editor(s) if s.dirty);
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close && dirty {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm = Some(Confirm::Close);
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
        self.finish_session();
        self.writer.sync();
        let _ = autosave::mark_clean_exit(&self.settings_dir);
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/app/app.rs"]
mod tests;
