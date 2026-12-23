//! The project format: every field and enum value, and what a newer app's content does to a load.

use std::collections::BTreeSet;

use serde_json::{json, Value};

use super::*;
use crate::harmony::{Harmony, Key};
use crate::model::{GraceKind, GraceNote, Legato, LegatoLink, Measure, Note, TimePos, TimeSignature, Track, TrackRole, Tuning};
use crate::undo::{SavedHistory, UndoStack};

/// Every value of an enum; adding one breaks the `match` until it is listed.
macro_rules! variants {
    ($ty:ident: $($v:ident),+) => {{
        let all = [$($ty::$v),+];
        match all[0] { $($ty::$v)|+ => {} }
        all
    }};
}

/// A file with every field and enum value set to something that is written (no `..`, so a new field
/// has to be added here).
fn full() -> ProjectFile {
    let tracks: Vec<Track> = variants!(TrackRole: Guitar, Bass, Drums, Other)
        .into_iter()
        .zip(1..)
        .map(|(role, id)| Track {
            id,
            name: "t".into(),
            role,
            audio_path: Some("a".into()),
            audio_rel_path: Some("r".into()),
            offset_sec: 0.5,
            volume: 1.0,
            muted: false,
            solo: false,
            spectrogram_collapsed: false,
            use_for_beats: true,
        })
        .collect();
    let techniques = variants!(Technique: Slide, ShiftSlide, Tap, Slap, Pop, Bend, Harmonic, PalmMute, Tie, Dead, PinchHarmonic);
    let legatos = variants!(Legato: HammerOn, PullOff);
    // The default grace kind is not written.
    let graces = variants!(GraceKind: Acciaccatura, Appoggiatura, StrokeDown, StrokeUp, PreBend);
    let notes = (1..=techniques.len() as u64)
        .map(|id| {
            let i = id as usize - 1;
            Note {
                id,
                midi: 60,
                start: TimePos { measure: 1, tick: 1 },
                end: TimePos { measure: 1, tick: 2 },
                string_fret: Some((1, 2)),
                locked_fret: true,
                technique: Some(techniques[i]),
                vibrato: true,
                ghost: true,
                link_to: Some(id),
                legato: Some(LegatoLink { kind: legatos[i % legatos.len()], from: id }),
                grace_of: Some(GraceNote { main: id, kind: graces[i % graces.len()], on_beat: false }),
            }
        })
        .collect();
    let measure = Measure {
        id: 1,
        start_sec: 0.5,
        tempo_bpm: 90.0,
        time_sig: TimeSignature { numerator: 3, denominator: 8 },
        anchored: true,
        let_ring: true,
        locked: true,
        repeat_start: true,
        repeat_end: Some(2),
        repeat_of: None,
        repeat_pass: 1,
    };
    let copy = Measure { id: 2, repeat_of: Some(1), repeat_start: false, repeat_end: None, repeat_pass: 2, ..measure.clone() };
    let project = Project {
        tracks,
        source_track: 1,
        measures: vec![measure, copy],
        next_measure_id: 3,
        tuning: Tuning { name: "u".into(), open_strings: vec![40] },
        capo: 1,
        reference_hz: 432.0,
        notes,
        harmony: Harmony { pins: vec![1.0], chord_edits: vec![(1.0, "C".to_owned())], key_edits: vec![(1.0, Key { tonic: 1, minor: true })] },
        analyse_tempo: "55-72".to_owned(),
        analyse_sig: Some(TimeSignature { numerator: 3, denominator: 8 }),
    };
    ProjectFile { version: CURRENT_VERSION, revision: CURRENT_REVISION, project_id: Uuid::nil(), history: Some(history(&project)), project, lossy: false }
}

/// One edit that changes every undoable group of `p` (whichever way it is undone), weighted.
fn history(p: &Project) -> SavedHistory {
    let mut stack = UndoStack::new();
    let mut before = p.clone();
    stack.push(before.transact_infallible("e", |b| {
        b.tracks[0].name = "x".into();
        b.source_track = 2;
        b.measures[0].tempo_bpm = 91.0;
        b.tuning.name = "v".into();
        b.capo = 2;
        b.reference_hz = 433.0;
        b.harmony.pins.push(2.0);
        b.notes.remove(0);
        b.notes[0].midi = 61;
        let mut added = b.notes[0].clone();
        added.id = 99;
        b.notes.push(added);
    }));
    let mut saved = serde_json::to_value(stack.to_saved()).unwrap();
    saved["done"][0]["weight"] = json!(2);
    serde_json::from_value(saved).unwrap()
}

fn shape(value: &Value, path: &str, out: &mut BTreeSet<String>) {
    match value {
        Value::Object(o) => o.iter().for_each(|(k, v)| shape(v, &format!("{path}.{k}"), out)),
        Value::Array(a) => a.iter().for_each(|v| shape(v, &format!("{path}[]"), out)),
        Value::String(s) => {
            out.insert(format!("{path} = {s}"));
        }
        _ => {
            out.insert(path.to_owned());
        }
    }
}

#[test]
fn the_format_matches_its_snapshot() {
    let mut lines = BTreeSet::new();
    shape(&serde_json::from_str(&to_json(&full()).unwrap()).unwrap(), "", &mut lines);
    let now: String = lines.iter().map(|l| format!("{l}\n")).collect();
    let committed = include_str!("format_shape.txt").replace('\r', "");
    assert!(
        now == committed,
        "The project format changed. Update dev/tests/unit/core/format_shape.txt with the text below; \
         after the first release, also decide between bumping CURRENT_REVISION (compatible addition) \
         and CURRENT_VERSION (an older app cannot safely read the file).\n{now}"
    );
}

#[test]
fn a_file_with_every_value_set_reads_back() {
    // The links of `full` point anywhere, which a load only touches when lossy.
    let f = full();
    assert_eq!(from_json(&to_json(&f).unwrap()).unwrap(), f);
}

/// Notes 1 -> 2 -> 3 joined by `kind`, and a grace note (4) leading into note 2, saved with history.
fn chain(kind: crate::links::LinkType) -> Value {
    let mut p = Project::new(Track::new(1, "g", TrackRole::Guitar), 10.0, 120.0, TimeSignature::COMMON);
    for (id, midi) in [(1, 60), (2, 62), (3, 64)] {
        let at = f64::from(id as u8 - 1);
        p.notes.push(Note::new(id, midi, TimePos::at(1, at), TimePos::at(1, at + 1.0)));
    }
    p.link_notes(1, 2, kind).unwrap();
    p.link_notes(2, 3, kind).unwrap();
    let mut grace = Note::new(4, 61, TimePos::at(1, 0.9), TimePos::at(1, 1.0));
    grace.grace_of = Some(GraceNote { main: 2, kind: GraceKind::Appoggiatura, on_beat: false });
    grace.link_to = Some(2);
    grace.technique = Some(Technique::Slide);
    p.notes.push(grace);
    let mut stack = UndoStack::new();
    stack.push(p.set_reference(432.0).unwrap());
    let mut f = ProjectFile::new(p);
    f.history = stack.to_saved();
    let loaded = from_json(&to_json(&f).unwrap()).unwrap();
    assert!(!loaded.lossy && loaded.history.is_some());
    serde_json::from_str(&to_json(&f).unwrap()).unwrap()
}

fn lossy(value: &Value) -> Project {
    let f = from_json(&value.to_string()).unwrap();
    assert!(f.lossy && f.history.is_none());
    f.project
}

#[test]
fn an_unknown_technique_takes_its_link() {
    let mut v = chain(crate::links::LinkType::Slide);
    v["project"]["notes"][1]["technique"] = json!("Whammy");
    let p = lossy(&v);
    let links: Vec<_> = p.notes.iter().map(|n| (n.technique, n.link_to)).collect();
    assert_eq!(links[..3], [(Some(Technique::Slide), Some(2)), (None, None), (None, None)]);
}

#[test]
fn an_unknown_legato_kind_removes_that_legato() {
    let mut v = chain(crate::links::LinkType::Legato);
    v["project"]["notes"][1]["legato"]["kind"] = json!("Tap");
    let p = lossy(&v);
    assert_eq!(p.notes.iter().map(|n| n.legato.map(|l| l.from)).collect::<Vec<_>>()[..3], [None, None, Some(2)]);
}

#[test]
fn an_unknown_grace_kind_removes_the_note_and_what_points_at_it() {
    let mut v = chain(crate::links::LinkType::Slide);
    v["project"]["notes"][3]["grace_of"]["kind"] = json!("Bend-in");
    // A link into the removed note goes with it.
    v["project"]["notes"][2]["link_to"] = json!(4);
    v["project"]["notes"][2]["technique"] = json!("Slide");
    let p = lossy(&v);
    assert_eq!(p.notes.iter().map(|n| n.id).collect::<Vec<_>>(), [1, 2, 3]);
    assert_eq!((p.notes[2].link_to, p.notes[2].technique, p.notes[1].link_to), (None, None, Some(3)));
}

#[test]
fn other_unreadable_values_are_dropped_alone() {
    let mut v = chain(crate::links::LinkType::Slide);
    v["project"]["tracks"][0]["role"] = json!("Vocals");
    assert_eq!(lossy(&v).tracks[0].role, TrackRole::Other);
    let mut v = chain(crate::links::LinkType::Slide);
    v["project"]["notes"][0]["string_fret"] = json!("open");
    v["project"]["notes"][0]["locked_fret"] = json!(true);
    v["project"]["notes"][1]["link_to"] = json!("next");
    v["project"]["analyse_sig"] = json!("maybe");
    v["project"]["tuning"] = json!(7);
    let p = lossy(&v);
    assert_eq!((p.notes[0].string_fret, p.notes[0].locked_fret, p.notes[0].link_to), (None, false, Some(2)));
    assert_eq!((p.notes[1].link_to, p.notes[1].technique), (None, None));
    assert!(p.analyse_sig.is_none() && p.tuning == Tuning::standard());
    let mut v = chain(crate::links::LinkType::Slide);
    v["history"]["done"][0]["delta"]["capo"] = json!("high");
    lossy(&v);
}

#[test]
fn a_newer_revision_only_discards_the_history_and_unknown_keys_are_ignored() {
    let mut v = chain(crate::links::LinkType::Slide);
    v["project"]["notes"][0]["shine"] = json!(true);
    v["extra"] = json!({});
    let same = from_json(&v.to_string()).unwrap();
    assert!(!same.lossy && same.history.is_some());
    v["revision"] = json!(CURRENT_REVISION + 1);
    assert_eq!(lossy(&v).notes, same.project.notes);
}

#[test]
fn broken_required_data_stays_an_error() {
    for (key, bad) in [("midi", json!("C")), ("start", json!(null))] {
        let mut v = chain(crate::links::LinkType::Slide);
        v["revision"] = json!(CURRENT_REVISION + 1);
        v["project"]["notes"][0][key] = bad;
        assert!(from_json(&v.to_string()).is_err(), "{key}");
    }
}

#[test]
fn entries_are_one_line_each() {
    let text = to_json(&full()).unwrap();
    let note = text.lines().find(|l| l.contains("\"midi\":")).unwrap();
    assert!(note.trim_start().starts_with('{') && note.trim_end().trim_end_matches(',').ends_with('}'));
    assert!(text.lines().count() < 400);
}

#[test]
fn a_file_without_ghost_reads_as_not_ghost_and_false_is_not_written() {
    let mut p = Project::new(Track::new(1, "g", TrackRole::Guitar), 10.0, 120.0, TimeSignature::COMMON);
    p.notes.push(Note::new(1, 60, TimePos::at(1, 0.0), TimePos::at(1, 1.0)));
    let json = to_json(&ProjectFile::new(p.clone())).unwrap();
    assert!(!json.contains("ghost"));
    assert!(!from_json(&json).unwrap().project.notes[0].ghost);
    p.notes[0].ghost = true;
    let back = from_json(&to_json(&ProjectFile::new(p)).unwrap()).unwrap();
    assert!(back.project.notes[0].ghost && !back.lossy);
}
