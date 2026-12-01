use super::*;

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
