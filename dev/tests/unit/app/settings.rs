use super::*;
use serde_json::{json, Value};

fn load(path: &Path) -> Settings {
    Settings::load(path).0
}

fn recent(path: &str) -> RecentProject {
    RecentProject { path: path.into(), name: path.into(), ..Default::default() }
}

#[test]
fn recent_is_deduped_capped_and_ordered() {
    let mut s = Settings::default();
    for i in 0..15 {
        s.push_recent(recent(&format!("/p{i}")));
    }
    assert_eq!(s.recent.len(), MAX_RECENT);
    s.push_recent(recent("/p10"));
    assert_eq!(s.recent[0].path, Path::new("/p10"));
    assert_eq!(s.recent.iter().filter(|r| r.path == Path::new("/p10")).count(), 1);
    s.remove_recent(Path::new("/p10"));
    assert_eq!(s.recent.len(), MAX_RECENT - 1);
    s.push_recent(RecentProject { thumbnail: Some(vec![1; 200]), ..recent("/t") });
    assert_eq!(s.recent[0].thumbnail.as_ref().map(Vec::len), Some(MAX_THUMBNAIL_BYTES));
}

#[test]
fn every_setting_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sub/settings.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut s = Settings { accent: Some([1, 2, 3]), autosave_secs: 99, keep_pitch: false, ..Default::default() };
    s.push_recent(RecentProject { thumbnail: Some(vec![3]), ..recent("/a") });
    std::fs::write(&path, serde_json::to_vec_pretty(&s).unwrap()).unwrap();
    assert_eq!(load(&path), s);
}

#[test]
fn missing_corrupt_and_partial_files_give_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.json");
    assert_eq!(load(&path), Settings::default());
    std::fs::write(&path, b"{ not json").unwrap();
    assert_eq!(load(&path), Settings::default());
    std::fs::write(&path, br#"{"keep_pitch": false}"#).unwrap();
    let s = load(&path);
    assert!(!s.keep_pitch && s.autosave_enabled && s.autosave_secs == 30);
}

#[test]
fn display_defaults_are_clamped() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.json");
    std::fs::write(&path, br#"{"spectro_black": 0.9, "spectro_white": 0.1, "spectro_gamma": 99.0}"#).unwrap();
    let s = load(&path);
    assert!(s.spectro_white - s.spectro_black >= fretscribe_core::LEVELS_MIN_GAP - 1e-6);
    assert_eq!(s.spectro_gamma, *fretscribe_core::GAMMA_RANGE.end());
}

#[test]
fn a_bad_value_defaults_only_itself_and_unknown_keys_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let text = json!({
        "keep_pitch": false,
        "autosave_secs": "soon",
        "window_size": [800.0],
        "window_mode": "Tiny",
        "lane_options": 3,
        "undo_policy": { "min_entries": 7, "per_level": -1 },
        "snap_grid": { "divisions": [2, "x", 4] },
        "recent": [{ "path": "/a", "name": "a" }, 5, { "path": "/b", "name": "b" }],
        "toolbar": { "closed": ["Grid", "Nope"], "rows": [[["Project"], []]] },
        "later": { "x": [1] }
    });
    // A byte order mark is accepted.
    std::fs::write(&path, format!("\u{feff}{text}")).unwrap();
    let (s, problem) = Settings::load(&path);
    assert!(problem.is_none());
    let base = Settings::default();
    assert!(!s.keep_pitch);
    assert_eq!((s.autosave_secs, s.window_size, s.window_mode), (base.autosave_secs, None, base.window_mode));
    assert_eq!(s.lane_options, base.lane_options);
    assert_eq!(s.undo_policy, UndoPolicy { min_entries: 7, ..base.undo_policy });
    assert_eq!(s.snap_grid.divisions, [2, 4]);
    assert_eq!(s.recent.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    assert_eq!(s.toolbar.closed, [fretscribe_ui::toolbar_layout::Group::Grid]);
    assert_eq!(s.toolbar.rows, base.toolbar.rows);
    assert_eq!(serde_json::to_value(&s).unwrap()["later"], json!({ "x": [1] }));
}

#[test]
fn a_file_that_is_not_an_object_is_copied_aside() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    for bad in ["{ not json", "[1]", ""] {
        std::fs::write(&path, bad).unwrap();
        let (s, problem) = Settings::load(&path);
        assert_eq!(s, Settings::default());
        assert!(problem.is_some_and(|p| !p.keep_original && p.message.contains("settings.json.bad")));
        assert_eq!(std::fs::read_to_string(dir.path().join("settings.json.bad")).unwrap(), bad);
    }
    // The copy cannot be made: the original must stay.
    std::fs::remove_file(dir.path().join("settings.json.bad")).unwrap();
    std::fs::create_dir(dir.path().join("settings.json.bad")).unwrap();
    assert!(Settings::load(&path).1.is_some_and(|p| p.keep_original));
}

#[test]
fn state_is_read_over_the_new_project_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let settings = Settings { spectro_black: 0.1, spectro_white: 0.6, snap_grid: SnapGrid { divisions: vec![3] }, ..Default::default() };
    let base = settings.new_project_ui();
    let path = state_path(dir.path(), Uuid::nil());
    assert_eq!(load_state(&path, base.clone()), base);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    for stale in ["", "{ not json", "null"] {
        std::fs::write(&path, stale).unwrap();
        assert_eq!(load_state(&path, base.clone()), base);
    }
    let text: Value = json!({
        "loop_enabled": true,
        "speed": "fast",
        "view": { "scroll_sec": 2.0, "pixels_per_sec": null },
        "selected_region": [1.0, 2.0],
        "tracks": [{ "id": 1, "volume": 0.5 }, { "id": "two" }, { "id": 3, "muted": true }],
        "lane_rows": [[1, 20], [2]]
    });
    std::fs::write(&path, text.to_string()).unwrap();
    let ui = load_state(&path, base.clone());
    assert!(ui.loop_enabled);
    assert_eq!((ui.speed, &ui.snap_grid, ui.spectro_white), (base.speed, &base.snap_grid, 0.6));
    assert_eq!((ui.view.scroll_sec, ui.view.pixels_per_sec), (2.0, base.view.pixels_per_sec));
    assert_eq!((ui.selected_region, ui.lane_rows), (Some((1.0, 2.0)), vec![(1, 20)]));
    assert_eq!(ui.tracks.iter().map(|t| (t.id, t.volume, t.muted)).collect::<Vec<_>>(), [(1, 0.5, false), (3, 1.0, true)]);
}
