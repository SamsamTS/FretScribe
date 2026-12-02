use super::*;
use fretscribe_core::{UiState, Uuid};

#[test]
fn home_status_cache_expires_on_age_or_list_change() {
    let mut settings = Settings::default();
    let entry = |p: &str| RecentProject { path: p.into(), name: p.into(), ..Default::default() };
    settings.recent = vec![entry("a.fretscribe")];
    let map = HashMap::from([(PathBuf::from("a.fretscribe"), TileStatus::Ok)]);
    assert!(home_status_fresh(Duration::from_secs(1), &map, &settings));
    assert!(!home_status_fresh(HOME_STATUS_TTL, &map, &settings));
    settings.recent.push(entry("b.fretscribe"));
    assert!(!home_status_fresh(Duration::ZERO, &map, &settings));
    settings.recent = vec![entry("c.fretscribe")];
    assert!(!home_status_fresh(Duration::ZERO, &map, &settings));
}

#[test]
fn missing_project_file_is_reported_without_parsing() {
    assert_eq!(tile_status(Path::new("/nonexistent/x.fretscribe")), TileStatus::MissingProject);
}

fn lossy_session(path: Option<PathBuf>) -> Session {
    let mut file = ProjectFile::new(fretscribe_core::testkit::project(2.0));
    file.lossy = true;
    Session::new(file, Default::default(), path, AudioStore::default(), &Default::default(), LutSet::scan(None))
}

#[test]
fn a_lossy_original_is_only_written_after_a_save_as() {
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("song.fretscribe");
    std::fs::write(&original, "newer").unwrap();
    let mut s = lossy_session(Some(original.clone()));
    // A plain Save asks for a path, suggesting another name; cancelling changes nothing.
    let mut asked = String::new();
    let cancel = save_path(&s, false, |name| {
        asked = name;
        None
    });
    assert_eq!(cancel, None);
    assert!(asked.ends_with(" (copy).fretscribe"), "{asked}");
    assert_eq!(save_path(&s, false, |_| None), None);
    assert_eq!(std::fs::read_to_string(&original).unwrap(), "newer");
    let target = save_path(&s, false, |_| Some(dir.path().join("copy"))).unwrap();
    assert_eq!(target, dir.path().join("copy.fretscribe"));
    s.save_to(&target).unwrap();
    assert_eq!(save_path(&s, false, |_| None), Some(target));
    assert_eq!(std::fs::read_to_string(&original).unwrap(), "newer");
}

#[test]
fn the_lossy_dialog_defaults_to_save_as_and_can_be_dismissed() {
    use egui::{Event, Pos2};
    let ctx = Context::default();
    theme::install_fonts(&ctx);
    theme::apply(&ctx);
    let frame = |s: &mut Session, events: Vec<Event>| {
        let mut save_as = false;
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(900.0, 600.0))), events, ..Default::default() };
        let out = ctx.run_ui(raw, |ui| save_as = lossy_dialog(ui.ctx(), s));
        (save_as, out.shapes)
    };
    let mut s = lossy_session(None);
    for _ in 0..3 {
        assert!(!frame(&mut s, vec![]).0);
    }
    let enter = Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() };
    assert!(frame(&mut s, vec![enter]).0 && !s.lossy_warning);

    let mut s = lossy_session(None);
    let shapes = (0..3).map(|_| frame(&mut s, vec![]).1).last().unwrap();
    let pos = shapes.iter().find_map(|c| match &c.shape {
        egui::Shape::Text(t) if t.galley.text() == "Continue without saving" => Some(t.visual_bounding_rect().center()),
        _ => None,
    });
    let pos = pos.unwrap();
    let button = |pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    for events in [vec![Event::PointerMoved(pos)], vec![button(true)], vec![button(false)]] {
        assert!(!frame(&mut s, events).0);
    }
    assert!(!s.lossy_warning && save_path(&s, false, |_| None).is_none(), "still protected");
}

/// The shell without a window, keeping its files in `dir`.
fn app(dir: &Path) -> App {
    App {
        tabs: TabList::new(Screen::Home),
        settings: Default::default(),
        settings_path: dir.join("settings.json"),
        settings_file: Some(Throttle::new(Settings::default())),
        settings_dir: dir.to_owned(),
        luts: LutSet::scan(None),
        missing_lut_dir: None,
        writer: Writer::spawn(),
        toasts: Vec::new(),
        confirm: None,
        closing: None,
        recover: Vec::new(),
        shown: None,
        instance: None,
        allow_close: false,
        last_size: None,
        window_mode: WindowMode::default(),
        home_status: None,
    }
}

fn editor(app: &mut App) -> &mut Session {
    match app.tabs.active_mut() {
        Screen::Editor(s) => s,
        _ => panic!("no project is open"),
    }
}

/// Closes the project of the shown tab, as closing the tab does, leaving its home page.
fn finish(app: &mut App) {
    let t = app.tabs.active_id();
    app.finish_tab(t);
    app.set_screen(t, Screen::Home);
}

fn save_asking(app: &mut App, as_new: bool, ask: impl FnOnce(String) -> Option<PathBuf>) {
    let t = app.tabs.active_id();
    app.save_asking(t, as_new, ask);
}

fn open_project(app: &mut App, path: &Path) {
    let t = app.tabs.active_id();
    app.open_path(path, t);
}

fn saved_state(app: &App, id: Uuid) -> Option<UiState> {
    app.writer.sync();
    let path = state_path(&app.settings_dir, id);
    path.exists().then(|| load_state(&path, UiState::default()))
}

fn open_new(app: &mut App) -> Uuid {
    let file = ProjectFile::new(fretscribe_core::testkit::project(8.0));
    let id = file.project_id;
    let t = app.tabs.active_id();
    app.open_file(t, file, None, true);
    id
}

#[test]
fn nothing_is_written_until_something_changes_and_a_discarded_new_project_leaves_no_state() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path());
    let id = open_new(&mut app);
    app.persist(false);
    assert_eq!(saved_state(&app, id), None);
    assert!(!app.settings_path.exists());
    editor(&mut app).ui.loop_enabled = true;
    app.settings.borrow_mut().keep_pitch = false;
    app.persist(false);
    assert!(saved_state(&app, id).is_some_and(|s| s.loop_enabled && !s.ever_saved));
    assert!(!Settings::load(&app.settings_path).0.keep_pitch);
    // The next change waits its turn, then closing flushes it.
    app.settings.borrow_mut().keep_pitch = true;
    assert!(app.persist(false).is_some());
    finish(&mut app);
    assert_eq!(saved_state(&app, id), None);
    assert!(Settings::load(&app.settings_path).0.keep_pitch);
}

#[test]
fn state_survives_closing_without_saving_and_save_as_copies_it() {
    let dir = tempfile::tempdir().unwrap();
    let (first, second) = (dir.path().join("a.fretscribe"), dir.path().join("b.fretscribe"));
    let mut app = app(dir.path());
    let id = open_new(&mut app);
    save_asking(&mut app, false, |_| Some(first.clone()));
    assert!(saved_state(&app, id).is_some_and(|s| s.ever_saved));
    {
        let s = editor(&mut app);
        s.ui.loop_enabled = true;
        s.project.tracks[0].volume = 0.25;
        s.dirty = true;
    }
    finish(&mut app);
    open_project(&mut app, &first);
    let s = editor(&mut app);
    assert!(s.ui.loop_enabled && !s.dirty);
    assert_eq!(s.project.tracks[0].volume, 0.25);

    editor(&mut app).ui.speed = 0.5;
    // Cancelled, then failing: the project keeps its id and file.
    save_asking(&mut app, true, |_| None);
    save_asking(&mut app, true, |_| Some(dir.path().join("missing/c")));
    let s = editor(&mut app);
    assert_eq!((s.project_id, s.path.clone()), (id, Some(first.clone())));
    save_asking(&mut app, true, |_| Some(second.clone()));
    let copy = editor(&mut app).project_id;
    assert_ne!(copy, id);
    assert_eq!(saved_state(&app, copy), saved_state(&app, id));
    assert!(saved_state(&app, copy).is_some_and(|s| s.speed == 0.5));
    editor(&mut app).ui.speed = 0.75;
    finish(&mut app);
    assert_eq!(saved_state(&app, id).map(|s| s.speed), Some(0.5));
    assert_eq!(saved_state(&app, copy).map(|s| s.speed), Some(0.75));
}
