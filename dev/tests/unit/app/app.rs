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
    assert_eq!(tile_status(Path::new("/nonexistent/x.fretscribe"), &mut TileCache::new()), TileStatus::MissingProject);
}

#[test]
fn a_changed_or_deleted_project_updates_its_tile() {
    let dir = tempfile::tempdir().unwrap();
    let (path, audio) = (dir.path().join("p.fretscribe"), dir.path().join("a.wav"));
    std::fs::write(&audio, []).unwrap();
    let mut project = fretscribe_core::testkit::project(2.0);
    project.tracks[0].audio_path = Some(audio.clone());
    let save = |p: &fretscribe_core::Project| fretscribe_core::save_project(&path, &ProjectFile::new(p.clone())).unwrap();
    let mut cache = TileCache::new();
    let mut status = || tile_status(&path, &mut cache);
    save(&project);
    assert_eq!(status(), TileStatus::Ok);
    std::fs::remove_file(&audio).unwrap();
    assert_eq!(status(), TileStatus::MissingAudio);
    project.tracks[0].audio_path = None;
    save(&project);
    assert_eq!(status(), TileStatus::Ok);
    std::fs::write(&path, "broken").unwrap();
    assert_eq!(status(), TileStatus::MissingProject);
    std::fs::remove_file(&path).unwrap();
    assert_eq!(status(), TileStatus::MissingProject);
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
        history_open: false,
        tabs: TabList::new(Screen::Home),
        settings: Default::default(),
        settings_path: dir.join("settings.json"),
        settings_file: Some(Throttle::new(Settings::default())),
        settings_dir: dir.to_owned(),
        luts: LutSet::scan(None),
        missing_lut_dir: None,
        writer: Writer::spawn(),
        toasts: Default::default(),
        confirm: None,
        closing: None,
        recover: Vec::new(),
        shown: None,
        instance: None,
        allow_close: false,
        last_size: None,
        window_mode: WindowMode::default(),
        home_status: None,
        tile_cache: TileCache::new(),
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

/// Writes a project file with a fresh id and returns its path.
fn project_file(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    fretscribe_core::save_project(&path, &ProjectFile::new(fretscribe_core::testkit::project(8.0))).unwrap();
    path
}

fn ctx() -> Context {
    Context::default()
}

#[test]
fn opening_reuses_the_home_tab_selects_an_open_file_and_closes_the_home_tab_it_came_from() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (project_file(dir.path(), "a.fretscribe"), project_file(dir.path(), "b.fretscribe"));
    let mut app = app(dir.path());
    let home = app.tabs.active_id();
    app.open_path(&a, home);
    assert_eq!(app.tabs.ids(), [home], "the home tab took it");
    app.open_path(&b, home);
    assert_eq!(app.tabs.ids().len(), 2);
    let second = app.tabs.active_id();
    let fresh = app.tabs.add(Screen::Home);
    app.open_path(&a, fresh);
    assert_eq!((app.tabs.ids(), app.tabs.active_id()), ([home, second].to_vec(), home), "a's tab selected, the home tab gone");
    let count = |app: &App| app.toasts.get(&home).map_or(0, Vec::len);
    let (before, toasts) = (app.tabs.ids(), count(&app));
    app.open_path(&dir.path().join("missing.fretscribe"), home);
    assert_eq!((app.tabs.ids(), app.tabs.active_id(), count(&app)), (before, home, toasts + 1));
}

#[test]
fn save_as_onto_a_file_open_in_another_tab_is_refused_and_a_new_file_gets_a_new_id() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (project_file(dir.path(), "a.fretscribe"), project_file(dir.path(), "b.fretscribe"));
    let mut app = app(dir.path());
    let home = app.tabs.active_id();
    app.open_path(&a, home);
    app.open_path(&b, home);
    let id = editor(&mut app).project_id;
    save_asking(&mut app, true, |_| Some(a.clone()));
    assert_eq!((editor(&mut app).project_id, editor(&mut app).path.clone()), (id, Some(b.clone())));
    assert!(editor(&mut app).toasts.iter().any(|t| t.error && t.text.contains("another tab")), "refused with a toast");
    let c = dir.path().join("c.fretscribe");
    save_asking(&mut app, true, |_| Some(c.clone()));
    assert_ne!(editor(&mut app).project_id, id);
}

#[test]
fn copies_of_one_project_in_two_tabs_get_separate_recovery_copies() {
    let dir = tempfile::tempdir().unwrap();
    let a = project_file(dir.path(), "a.fretscribe");
    let copy = dir.path().join("copy.fretscribe");
    std::fs::copy(&a, &copy).unwrap();
    let mut app = app(dir.path());
    let home = app.tabs.active_id();
    app.open_path(&a, home);
    app.open_path(&copy, home);
    let recoveries: Vec<_> = app.tabs.iter_mut().filter_map(|(_, s)| if let Screen::Editor(s) = s { Some((s.project_id, s.recovery.clone())) } else { None }).collect();
    assert_eq!(recoveries.len(), 2);
    assert_eq!(recoveries[0].0, recoveries[1].0);
    assert_ne!(recoveries[0].1, recoveries[1].1);
}

#[test]
fn background_tabs_keep_their_state_and_closing_asks_tab_by_tab_until_cancel() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b, c) = (project_file(dir.path(), "a.fretscribe"), project_file(dir.path(), "b.fretscribe"), project_file(dir.path(), "c.fretscribe"));
    let mut app = app(dir.path());
    let first = app.tabs.active_id();
    for p in [&a, &b, &c] {
        app.open_path(p, first);
    }
    let ids = app.tabs.ids();
    assert_eq!(ids.len(), 3);
    for t in &ids[..2] {
        app.session(*t).unwrap().dirty = true;
    }
    // A background tab's state is written too.
    app.session(ids[0]).unwrap().ui.playhead_sec = 3.5;
    app.persist(true);
    let id0 = app.session(ids[0]).unwrap().project_id;
    assert_eq!(saved_state(&app, id0).map(|u| u.playhead_sec), Some(3.5));

    app.request_close(&ctx(), ids.clone(), false);
    assert_eq!((app.confirm, app.tabs.active_id()), (Some(ids[0]), ids[0]));
    app.answer(&ctx(), ids[0], Choice::Discard);
    assert_eq!(app.confirm, Some(ids[1]), "next tab asked");
    app.answer(&ctx(), ids[1], Choice::Cancel);
    assert!(app.closing.is_none() && app.confirm.is_none());
    assert_eq!(app.tabs.ids(), ids[1..].to_vec(), "the cancelled tab and the one after it stay");
}

#[test]
fn closing_a_neighbour_selects_the_right_one_else_the_left_and_the_last_closes_the_app() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path());
    let a = app.tabs.active_id();
    let (b, c) = (app.tabs.add(Screen::Home), app.tabs.add(Screen::Home));
    app.tabs.select(b);
    app.close_tab(&ctx(), b);
    assert_eq!(app.tabs.active_id(), c);
    app.close_tab(&ctx(), c);
    assert_eq!(app.tabs.active_id(), a);
    assert!(!app.allow_close);
    app.close_tab(&ctx(), a);
    assert!(app.allow_close);
}

#[test]
fn closing_the_last_project_leaves_an_empty_tab_and_closing_that_closes_the_app() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path());
    open_project(&mut app, &project_file(dir.path(), "a.fretscribe"));
    let t = app.tabs.active_id();
    assert!(matches!(app.tabs.get(t), Some(Screen::Editor(_))));
    app.close_tab(&ctx(), t);
    assert!(!app.allow_close);
    assert_eq!((app.tabs.ids(), matches!(app.tabs.get(t), Some(Screen::Home))), (vec![t], true));
    app.close_tab(&ctx(), t);
    assert!(app.allow_close);
}

#[test]
fn a_recovery_copy_remembers_its_original_only_while_that_is_the_same_project() {
    let dir = tempfile::tempdir().unwrap();
    let a = project_file(dir.path(), "a.fretscribe");
    let other = project_file(dir.path(), "other.fretscribe");
    let id = load_project(&a).unwrap().project_id;
    let auto = autosave_path(dir.path(), id, 0);
    std::fs::create_dir_all(auto.parent().unwrap()).unwrap();
    std::fs::write(origin_path(&auto), a.display().to_string()).unwrap();
    assert_eq!(autosave::original_of(&auto, id).map(|o| o.0), Some(a.clone()));
    std::fs::write(origin_path(&auto), other.display().to_string()).unwrap();
    assert!(autosave::original_of(&auto, id).is_none(), "another project now");
    std::fs::write(origin_path(&auto), dir.path().join("gone.fretscribe").display().to_string()).unwrap();
    assert!(autosave::original_of(&auto, id).is_none(), "missing");
    assert_ne!(autosave_path(dir.path(), id, 1), auto);
}

fn toast_width(ctx: &egui::Context, texts: &[&str]) -> f32 {
    let toasts: Vec<Toast> = texts.iter().map(|t| Toast::new(*t, false)).collect();
    let mut rect = egui::Rect::NOTHING;
    for _ in 0..4 {
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0))), ..Default::default() };
        let _ = ctx.run_ui(raw, |ui| rect = show_toasts(ui.ctx(), &toasts, ui.ctx().content_rect().bottom() - 12.0));
    }
    rect.width()
}

const LONG: &str = "Imported 12 measures and 340 notes from the Guitar Pro file";

#[test]
fn a_toast_is_as_wide_as_a_fresh_one_with_the_same_text_whatever_was_shown_before() {
    for ppp in [1.0, 1.25] {
        let fresh = |texts: &[&str]| {
            toast_width(
                &{
                    let c = egui::Context::default();
                    c.set_pixels_per_point(ppp);
                    c
                },
                texts,
            )
        };
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(ppp);
        let sequences: [&[&str]; 8] = [&[LONG], &["Saved"], &[LONG], &["Saved"], &["Saved", LONG], &[LONG, "Saved"], &["Saved"], &[LONG]];
        for texts in sequences {
            let got = toast_width(&ctx, texts);
            assert!((got - fresh(texts)).abs() < 0.01, "ppp {ppp} {texts:?}: {got} vs fresh {}", fresh(texts));
        }
    }
}

#[test]
fn a_hidden_tab_shows_no_dialog_and_the_shown_one_gets_a_scrim() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app(dir.path());
    open_new(&mut app);
    editor(&mut app).lossy_warning = true;
    let lossy = app.tabs.active_id();
    let other = app.tabs.add(Screen::Home);
    open_new(&mut app);
    let ctx = ctx();
    let frame = |app: &mut App| {
        let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0))), ..Default::default() };
        // An area is invisible on its first (sizing) frame.
        let _ = ctx.run_ui(raw.clone(), |ui| app.dialogs(ui.ctx()));
        let out = ctx.run_ui(raw, |ui| app.dialogs(ui.ctx()));
        out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.fill == theme::SCRIM))
    };
    assert_eq!(app.tabs.active_id(), other);
    assert!(!frame(&mut app), "the hidden tab's warning is not drawn");
    app.tabs.select(lossy);
    assert!(frame(&mut app), "shown with its scrim once the tab is selected");
}
