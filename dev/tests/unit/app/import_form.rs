use eframe::egui;
use fretscribe_core::ProjectFile;

use super::*;
use crate::form::build_project;
use crate::form_ui::FormState;
use crate::luts::LutSet;
use crate::store::AudioStore;

const FILE: &[u8] = include_bytes!("../../fixtures/import/pygp.gp5");

fn session() -> Session {
    Session::new(ProjectFile::new(fretscribe_core::testkit::project(2.0)), Default::default(), None, AudioStore::default(), &Default::default(), LutSet::scan(None))
}

fn panel() -> ImportPanel {
    ImportPanel::new("song.gp5".into(), "gp5", FILE.to_vec()).unwrap()
}

fn frame(ctx: &egui::Context, s: &mut Session, key: Option<egui::Key>) {
    for k in 0..3 {
        let events = key.filter(|_| k == 2).map(|key| egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Default::default() });
        let input = egui::RawInput { events: events.into_iter().collect(), screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0))), ..Default::default() };
        let _ = ctx.run_ui(input, |ui| show(ui.ctx(), s));
    }
}

#[test]
fn replacing_is_one_undoable_edit() {
    let (ctx, mut s) = (egui::Context::default(), session());
    let before = s.project.clone();
    s.import = Some(panel());
    frame(&ctx, &mut s, Some(egui::Key::Enter));
    assert!(s.import.is_none() && s.dirty);
    assert_eq!((s.project.notes.len(), s.project.capo), (8, 2));
    s.undo_redo(false);
    assert_eq!(s.project, before);
}

#[test]
fn appending_keeps_what_is_there() {
    let (ctx, mut s) = (egui::Context::default(), session());
    let before = s.project.notes.clone();
    let mut p = panel();
    p.merge = Merge::Append;
    s.import = Some(p);
    frame(&ctx, &mut s, Some(egui::Key::Enter));
    assert_eq!(&s.project.notes[..before.len()], &before[..]);
    assert_eq!(s.project.notes.len(), before.len() + 8);
    assert_eq!(s.project.capo, 0, "the project keeps its tuning");
}

#[test]
fn escape_changes_nothing() {
    let (ctx, mut s) = (egui::Context::default(), session());
    let before = s.project.clone();
    s.import = Some(panel());
    frame(&ctx, &mut s, Some(egui::Key::Escape));
    assert!(s.import.is_none() && !s.dirty);
    assert_eq!(s.project, before);
}

#[test]
fn the_new_project_form_needs_a_main_track_and_takes_the_notes_from_the_file() {
    let mut f = FormState::new(std::path::PathBuf::new(), "song".into(), false);
    f.import = Some(panel());
    f.import.as_mut().unwrap().refresh(vec![fretscribe_core::TimeSignature::COMMON], None);
    assert!(f.validated().is_err() && f.tracks().is_empty());
    f.set_main(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"));
    let v = f.validated().unwrap();
    assert_eq!((v.tempo, v.capo), (fretscribe_analysis::harmony::TempoHint::Steady(100.0), 2));
    assert_eq!(v.time_sig, Some(fretscribe_core::TimeSignature::new(3, 4)));
    let p = build_project(&v, 30.0, None).project;
    assert_eq!(p.notes.len(), 8);
    assert!(p.measures.len() >= 3 && p.measures.iter().take(3).map(|m| m.tempo_bpm).eq([100.0, 100.0, 140.0]));
    p.validate().unwrap();
}
