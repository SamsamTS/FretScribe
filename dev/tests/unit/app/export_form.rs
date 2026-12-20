use eframe::egui;
use fretscribe_core::ProjectFile;

use super::*;
use crate::luts::LutSet;
use crate::settings::Settings;
use crate::store::AudioStore;

fn session() -> Session {
    Session::new(ProjectFile::new(fretscribe_core::testkit::project(2.0)), Default::default(), None, AudioStore::default(), &Default::default(), LutSet::scan(None))
}

fn frame(ctx: &egui::Context, s: &mut Session, events: Vec<egui::Event>) -> String {
    let mut text = String::new();
    for k in 0..3 {
        let input =
            egui::RawInput { events: if k == 2 { events.clone() } else { Vec::new() }, screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0))), ..Default::default() };
        let out = ctx.run_ui(input, |ui| show(ui.ctx(), s));
        text = out.shapes.iter().filter_map(|c| if let egui::epaint::Shape::Text(t) = &c.shape { Some(t.galley.job.text.clone()) } else { None }).collect::<Vec<_>>().join("|");
    }
    text
}

fn key(k: egui::Key) -> Vec<egui::Event> {
    vec![egui::Event::Key { key: k, physical_key: Some(k), pressed: true, repeat: false, modifiers: Default::default() }]
}

fn tmp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fretscribe_export_form_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

use std::path::PathBuf;

#[test]
fn the_form_starts_from_the_view_and_the_settings() {
    let mut s = session();
    s.ui.guitar_8vb = false;
    s.ui.strict_beats = true;
    s.prefs_mut().export_format = Format::GuitarPro;
    let f = ExportForm::new(&s);
    assert_eq!((f.format, f.options.guitar_8vb, f.options.strict_beats), (Format::GuitarPro, false, true));
    assert_eq!(f.options.title, s.name());
    assert!(f.options.artist.is_empty());
}

#[test]
fn format_decides_the_extension_and_the_options_shown() {
    let mut s = session();
    let mut f = ExportForm::new(&s);
    f.options.title = "a/b:c".into();
    f.format = Format::MusicXml;
    assert_eq!(f.file_name(), "a_b_c.musicxml");
    s.export = Some(f.clone());
    let ctx = egui::Context::default();
    assert!(frame(&ctx, &mut s, Vec::new()).contains("TAB staff"));
    s.export.as_mut().unwrap().format = Format::GuitarPro;
    assert_eq!(s.export.as_ref().unwrap().file_name(), "a_b_c.gp5");
    s.export.as_mut().unwrap().options.gp_format = fretscribe_export::GpFormat::Gp;
    assert_eq!(s.export.as_ref().unwrap().file_name(), "a_b_c.gp");
    s.export.as_mut().unwrap().options.gp_format = fretscribe_export::GpFormat::Gp5;
    assert!(!frame(&ctx, &mut s, Vec::new()).contains("TAB staff"));
}

#[test]
fn escape_closes_without_touching_anything() {
    let mut s = session();
    let before = (s.project.clone(), s.ui.guitar_8vb, s.ui.strict_beats);
    s.export = Some(ExportForm::new(&s));
    let ctx = egui::Context::default();
    frame(&ctx, &mut s, key(egui::Key::Escape));
    assert!(s.export.is_none());
    assert_eq!((s.project.clone(), s.ui.guitar_8vb, s.ui.strict_beats), before);
    assert!(!s.undo.can_undo() && !s.dirty);
}

#[test]
fn the_form_belongs_to_its_tab() {
    let (mut a, mut b) = (session(), session());
    a.export = Some(ExportForm::new(&a));
    let ctx = egui::Context::default();
    assert!(frame(&ctx, &mut b, Vec::new()).is_empty() && b.export.is_none());
    assert!(frame(&ctx, &mut a, Vec::new()).contains("Export…"));
    a.export.as_mut().unwrap().options.artist = "half filled".into();
    frame(&ctx, &mut b, Vec::new());
    assert_eq!(a.export.as_ref().unwrap().options.artist, "half filled");
}

#[test]
fn export_changes_neither_the_view_nor_the_project_and_is_remembered() {
    let mut s = session();
    let before = (s.project.clone(), s.ui.guitar_8vb, s.ui.strict_beats);
    let mut f = ExportForm::new(&s);
    f.format = Format::MusicXml;
    f.options = ExportOptions { guitar_8vb: !s.ui.guitar_8vb, strict_beats: !s.ui.strict_beats, ..f.options };
    f.options.musicxml.tab_staff = true;
    s.export = Some(f);
    let path = tmp("a.musicxml");
    export_to(&mut s, &path);
    assert!(s.export.is_none());
    assert!(std::fs::read_to_string(&path).unwrap().contains("<staves>2</staves>"));
    assert_eq!((s.project.clone(), s.ui.guitar_8vb, s.ui.strict_beats), before);
    assert!(!s.undo.can_undo() && !s.dirty);
    assert!(s.prefs().export_musicxml.tab_staff);
    assert!(s.toasts.iter().any(|t| t.text.starts_with("Exported")));
    // The notation choices are not remembered: a new form starts from the view again.
    assert_eq!(ExportForm::new(&s).options.guitar_8vb, before.1);
}

#[test]
fn a_failed_write_keeps_the_form_open() {
    let mut s = session();
    s.export = Some(ExportForm::new(&s));
    export_to(&mut s, &tmp("no_such_dir/x/a.gp5"));
    assert!(s.export.is_some());
    assert!(s.toasts.iter().any(|t| t.error));
}

#[test]
fn remembered_values_reload_and_a_corrupt_one_defaults_only_itself() {
    let path = tmp("settings.json");
    let s = Settings { export_format: Format::GuitarPro, export_musicxml: fretscribe_export::MusicXmlOptions { tab_staff: true }, autosave_secs: 77, ..Settings::default() };
    std::fs::write(&path, serde_json::to_vec(&s).unwrap()).unwrap();
    let (loaded, _) = Settings::load(&path);
    assert_eq!((loaded.export_format, loaded.export_musicxml.tab_staff), (Format::GuitarPro, true));
    let mut json: serde_json::Value = serde_json::to_value(&s).unwrap();
    json["export_format"] = "Nope".into();
    std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
    let (loaded, _) = Settings::load(&path);
    assert_eq!(loaded.export_format, Format::MusicXml);
    assert!(loaded.export_musicxml.tab_staff);
    assert_eq!(loaded.autosave_secs, 77);
}
