use super::*;
use fretscribe_core::UiState;
use crate::loader::tests::{clicks, write_wav};

#[test]
fn q_change_recomputes_the_stored_spectrogram() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("a.wav");
    write_wav(&wav, 22_050, &clicks(22_050, 2.0, 0.5));
    let mut store = AudioStore::default();
    let mut job = LoadJob::spawn(vec![(1, wav)], 48_000, 40.0);
    while !job.is_finished() {
        job.poll(&mut store);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let file = ProjectFile::new(fretscribe_core::testkit::project(2.0));
    let mut s = Session::new(file, UiState::default(), None, store, &Default::default(), LutSet::scan(None));
    let (before, revision) = (s.store.tracks[&1].spectrogram.data.clone(), s.store.revision);
    for q in [8.0, 12.0] {
        s.ui.spectro_q = q;
        s.q_changed();
    }
    while s.poll_loads() {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_ne!(s.store.tracks[&1].spectrogram.data, before);
    assert!(s.store.revision > revision);
}

fn session() -> Session {
    let file = ProjectFile::new(fretscribe_core::testkit::project(2.0));
    Session::new(file, UiState::default(), None, AudioStore::default(), &Default::default(), LutSet::scan(None))
}

#[test]
fn only_the_undo_history_marks_a_project_unsaved() {
    let mut s = session();
    (s.project.tracks[0].volume, s.project.tracks[0].muted) = (0.5, true);
    s.ui.synth_preset = "Distortion".into();
    s.set_speed(0.5, false);
    s.seek(1.0);
    s.display_changed();
    s.rebuild_performance();
    assert!(!s.dirty && !s.prefs().keep_pitch);
    s.set_reference_hz(432.0);
    assert!(s.dirty);
    for redo in [false, true] {
        s.dirty = false;
        s.undo_redo(redo);
        assert!(s.dirty);
    }
}

#[test]
fn save_as_gives_a_saved_project_a_new_id_and_a_failed_save_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (first, second) = (dir.path().join("a.fretscribe"), dir.path().join("b.fretscribe"));
    let mut s = session();
    let id = s.project_id;
    s.save_to(&first).unwrap();
    assert_eq!(s.project_id, id);
    s.save_to(&first).unwrap();
    assert_eq!(s.project_id, id);
    s.dirty = true;
    assert!(s.save_to(&dir.path().join("no/c.fretscribe")).is_err());
    assert_eq!((s.project_id, s.path.as_deref(), s.dirty), (id, Some(first.as_path()), true));
    s.save_to(&second).unwrap();
    assert_ne!(s.project_id, id);
    let ids = [&first, &second].map(|p| fretscribe_core::load_project(p).unwrap().project_id);
    assert_eq!(ids, [id, s.project_id]);
}

#[test]
fn the_state_follows_the_widgets_and_the_mixer_and_is_restored() {
    let mut s = session();
    (s.project.tracks[0].volume, s.reference_track, s.ui.synth_on) = (0.25, 1, true);
    s.lanes.restore_rows(&[(1, 5)]);
    let state = s.state().clone();
    assert!(!state.ever_saved);
    let file = ProjectFile::new(fretscribe_core::testkit::project(2.0));
    let mut again = Session::new(file, state.clone(), None, AudioStore::default(), &Default::default(), LutSet::scan(None));
    assert_eq!(again.project.tracks[0].volume, 0.25);
    assert_eq!(again.state().lane_rows, state.lane_rows);
    assert_eq!(again.state().tracks, state.tracks);
}
