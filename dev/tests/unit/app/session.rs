use super::*;
use fretscribe_core::{Track, TrackRole, UiState};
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
fn the_synth_solo_releases_the_track_solos_and_keeps_the_synth_switch() {
    for on in [false, true] {
        let mut s = session();
        s.ui.synth_on = on;
        s.project.tracks[0].solo = true;
        s.set_synth_solo(true);
        assert!(s.ui.synth_solo && s.ui.synth_on == on && !s.project.tracks[0].solo);
        s.set_synth_solo(false);
        assert!(!s.ui.synth_solo && s.ui.synth_on == on);
    }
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

fn add_note(s: &mut Session, midi: u8, beat: f64) -> u64 {
    use fretscribe_core::{next_note_id, Note, TimePos};
    let id = next_note_id(&s.project);
    let edit = s.project.edit_notes("Add note", |p| {
        p.notes.push(Note::new(id, midi, TimePos::at(1, beat), TimePos::at(1, beat + 1.0)));
        Ok(())
    });
    s.push_note_edit(edit.unwrap(), false, &[id]);
    id
}

/// Undoes then redoes everything, checking the history holds.
fn rewind(s: &mut Session, steps: usize) {
    let notes = s.project.notes.clone();
    for redo in [false, true] {
        for _ in 0..steps {
            s.undo_redo(redo);
        }
        assert!(s.toasts.iter().all(|t| !t.text.contains("History")));
        assert!(!if redo { s.undo.can_redo() } else { s.undo.can_undo() });
    }
    assert_eq!(s.project.notes, notes);
}

#[test]
fn a_note_edit_and_its_tab_are_one_undo_step() {
    let mut s = session();
    let before = s.project.notes.clone();
    let id = add_note(&mut s, 64, 0.0);
    assert!(s.project.note(id).is_some_and(|n| n.string_fret.is_some()));
    assert_eq!(s.undo.undo_label(), Some("Add note"));
    add_note(&mut s, 76, 1.0);
    rewind(&mut s, 2);
    s.undo_redo(false);
    s.undo_redo(false);
    assert_eq!(s.project.notes, before);
}

#[test]
fn saving_and_reopening_keep_the_whole_history_and_the_saved_tab() {
    let dir = tempfile::tempdir().unwrap();
    let (first, second) = (dir.path().join("a.fretscribe"), dir.path().join("sub/b.fretscribe"));
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    let mut s = session();
    s.project.tracks[0].audio_path = Some(dir.path().join("x.wav"));
    add_note(&mut s, 64, 0.0);
    s.edit("Rename", |p| {
        p.tracks[0].name = "n".into();
        Ok::<_, std::convert::Infallible>(())
    });
    // The first save records relative paths, and so does a Save As elsewhere.
    s.save_to(&first).unwrap();
    rewind(&mut s, 2);
    s.save_to(&second).unwrap();
    rewind(&mut s, 2);
    // A saved tab the solver would not pick stays as saved.
    s.project.notes[0].string_fret = Some((3, 9));
    s.undo.clear();
    add_note(&mut s, 67, 2.0);
    s.project.notes[0].string_fret = Some((3, 9));
    s.save_to(&second).unwrap();
    let file = fretscribe_core::load_project(&second).unwrap();
    let mut r = Session::new(file, UiState::default(), Some(second), AudioStore::default(), &Default::default(), LutSet::scan(None));
    assert!(r.infer_missing().is_empty());
    assert_eq!(r.project.notes, s.project.notes);
    rewind(&mut r, 1);
}

#[test]
fn both_auto_fit_entry_points_use_the_toolbar_note_policy() {
    use fretscribe_core::{MeasureFit, NotePolicy, TimePos};
    let fit = |ends: [f64; 3]| ends.map(|end_sec| MeasureFit { end_sec, confidence: 0.9 }).to_vec();
    for policy in [NotePolicy::FollowGrid, NotePolicy::KeepAudioPosition] {
        for toggle in [false, true] {
            let mut s = Session::new(ProjectFile::new(fretscribe_core::testkit::project(6.0)), UiState::default(), None, AudioStore::default(), &Default::default(), LutSet::scan(None));
            s.ui.note_policy = policy;
            s.project.measures.iter_mut().for_each(|m| m.auto_fit = false);
            let (m1, m2) = (s.project.measures[0].id, s.project.measures[1].id);
            let (start, end) = (TimePos::at(m2, 0.0), TimePos::at(m2, 1.0));
            let id = fretscribe_core::next_note_id(&s.project);
            s.project.notes.push(fretscribe_core::Note::new(id, 60, start, end));
            s.refresh();
            let before = s.times.start_sec(id).unwrap();
            let request = if toggle { FitRequest::Toggle { measure_id: m1, propagate: false } } else { FitRequest::Grid { from: 0 } };
            s.apply_auto_fit(&fit([2.2, 4.0, 6.0]), request);
            assert_eq!(s.project.measures[1].start_sec, 2.2);
            let after = s.times.start_sec(id).unwrap();
            if policy == NotePolicy::FollowGrid {
                assert_eq!((s.project.note(id).unwrap().start, after), (start, 2.2));
            } else {
                assert!((after - before).abs() < 0.01, "stays with the audio: {before} {after} toggle={toggle}");
            }
        }
    }
}

#[test]
fn a_track_seek_snaps_to_the_division_or_the_beat_only_while_the_view_snap_is_on() {
    let mut s = Session::new(ProjectFile::new(fretscribe_core::testkit::project(6.0)), UiState::default(), None, AudioStore::default(), &Default::default(), LutSet::scan(None));
    s.prefs_mut().overview_snap = false;
    s.ui.snap_grid.divisions.clear();
    s.seek_snapped(0.7);
    assert_eq!(s.ui.playhead_sec, 0.7);
    s.prefs_mut().overview_snap = true;
    s.seek_snapped(0.7);
    assert!((s.ui.playhead_sec - 0.5).abs() < 1e-9, "beat when no division: {}", s.ui.playhead_sec);
    s.ui.snap_grid.divisions = vec![2];
    s.seek_snapped(0.7);
    assert!((s.ui.playhead_sec - 0.75).abs() < 1e-9, "eighth: {}", s.ui.playhead_sec);
    s.alt_held = true;
    s.seek_snapped(0.7);
    assert_eq!(s.ui.playhead_sec, 0.7, "Alt inverts");
    s.prefs_mut().overview_snap = false;
    s.seek_snapped(0.7);
    assert!((s.ui.playhead_sec - 0.75).abs() < 1e-9, "Alt snaps when the toggle is off");
}

#[test]
fn undo_and_redo_reload_the_audio_of_restored_tracks() {
    let dir = tempfile::tempdir().unwrap();
    let wav = dir.path().join("a.wav");
    write_wav(&wav, 22_050, &clicks(22_050, 2.0, 0.5));
    let mut s = session();
    let mut track = Track::new(0, "a", TrackRole::Guitar);
    track.audio_path = Some(wav.clone());
    let id = s.edit("Add track", |p| Ok::<_, std::convert::Infallible>(p.add_track(track))).unwrap();
    let loaded = |s: &mut Session| {
        let start = Instant::now();
        while s.poll_loads() && start.elapsed() < std::time::Duration::from_secs(60) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        s.store.tracks.get(&id).map(|t| t.prepared.duration_sec())
    };
    let full = |d: Option<f64>| d.is_some_and(|d| (d - 2.0).abs() < 0.01);
    s.load_tracks(vec![(id, wav)]);
    assert!(full(loaded(&mut s)));

    s.edit("Remove track", |p| p.remove_track(id).map(|_| ()));
    s.sync_tracks();
    assert!(loaded(&mut s).is_none());
    s.undo_redo(false);
    assert!(full(loaded(&mut s)));

    // Undo and redo of the addition.
    s.undo_redo(false);
    s.undo_redo(false);
    assert!(loaded(&mut s).is_none());
    s.undo_redo(true);
    assert!(full(loaded(&mut s)));

    // Removed and restored while still loading: loaded once.
    s.undo_redo(false);
    s.undo_redo(true);
    s.undo_redo(false);
    s.undo_redo(true);
    assert!(full(loaded(&mut s)));
    assert!(!s.poll_loads());
}

#[test]
fn a_dragged_barline_becomes_a_point_and_analyse_is_one_undo_step() {
    use fretscribe_analysis::harmony::{Downbeat, HarmonyResult};
    let file = ProjectFile::new(fretscribe_core::testkit::project(8.0));
    let mut s = Session::new(file, UiState::default(), None, AudioStore::default(), &Default::default(), LutSet::scan(None));
    add_note(&mut s, 60, 1.0);
    s.move_barline(1, 2.5, false, fretscribe_core::NotePolicy::KeepAudioPosition);
    assert_eq!(s.project.harmony.pins, [2.5]);
    let before = s.project.clone();
    let downbeats = [0.0, 1.5, 3.0].map(|time_sec| Downbeat { beat_index: 0, time_sec, confidence: 0.9 }).to_vec();
    let result = HarmonyResult { downbeats, tempo_hint_matched: true, ..HarmonyResult::default() };
    s.apply_analysis(&result, Some(fretscribe_core::TimeSignature::COMMON));
    assert_eq!(s.project.measures[1].start_sec, 1.5);
    // The alignment that follows an analysis joins its undo step.
    let fits: Vec<_> = [1.6, 3.0, 4.5].map(|end_sec| fretscribe_core::MeasureFit { end_sec, confidence: 1.0 }).to_vec();
    s.apply_auto_fit(&fits, FitRequest::Analysed);
    assert_eq!(s.project.measures[1].start_sec, 1.6);
    s.undo_redo(false);
    assert_eq!((&s.project.measures, &s.project.notes), (&before.measures, &before.notes));
    s.project.harmony.pins = vec![s.project.measures[1].start_sec, 3.0];
    s.clear_point(1);
    assert_eq!(s.project.harmony.pins, [3.0]);
    s.set_harmony(false, &[(0.0, 0.5)], "Xyz");
    assert_eq!(s.project.harmony.chord_edits, [(0.25, "Xyz".to_owned())]);
    s.set_harmony(true, &[(0.0, 2.0)], "not a key");
    assert!(s.project.harmony.key_edits.is_empty());
    s.set_harmony(false, &[(0.0, 0.5)], "");
    assert!(s.project.harmony.chord_edits.is_empty());
}
