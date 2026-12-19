//! Pure data model and logic of FretScribe: no UI, no audio I/O.

mod delta;
pub mod edit;
pub mod error;
pub mod grace;
pub mod harmony;
pub mod links;
pub mod measures;
pub mod model;
mod overlap;
pub mod perform;
pub mod persist;
pub mod pitch;
pub mod repeat;
pub mod ring;
pub mod snap;
pub mod snap_note;
pub mod state;
pub mod stroke;
pub mod tempo;
#[cfg(all(any(test, feature = "test-support"), dev_tests))]
#[path = "../../../dev/tests/unit/core/testkit.rs"]
pub mod testkit;
pub mod tracks;
pub mod undo;
mod wire;

pub use uuid::Uuid;
pub use wire::strict_from_json;
pub use edit::{MeasureFit, NotePolicy, ProjectEdit};
pub use error::{CoreError, EditError, UndoError};
pub use grace::{
    default_grace_midi, grace_default_sec, grace_target_of, GraceError, LegatoError, LinkChange,
    ACCIACCATURA_SEC, APPOGGIATURA_SEC,
};
pub use harmony::{chord_label, key_label, parse_chord, parse_key, Chord, Harmony, Key, Quality, NO_CHORD};
pub use links::{infer_link, same_string_fit, ties_end, LinkError, LinkReport, LinkType, MAX_FRET};
pub use measures::{
    contiguous_same, generate_measures, measures_from_downbeats, recompute_starts, set_tempo, set_tempo_scoped, set_time_sig, set_time_sig_scoped, valid_tempo,
    Propagation,
};
pub use model::{TICKS_PER_BEAT, 
    GraceKind, GraceNote, Legato, LegatoLink, Measure, Note, Project, Technique, TimePos,
    TimeSignature, Track, TrackRole, Tuning, MAX_BPM, MIN_BPM,
};
pub use overlap::MIN_PIECE_BEATS;
pub use persist::{
    discard_autosave, from_json, load_autosave, load_project, save_autosave, save_project, to_json,
    write_atomic, ProjectFile, AUTOSAVE_GENERATIONS, CURRENT_REVISION, CURRENT_VERSION,
};
pub use pitch::{
    cents_of, cents_off, freq_to_midi_float, midi_to_freq, midi_to_name, ref_from_cents, PitchRef, parse_pitch, pitch_class_name, A4_MIDI, A4_RANGE_HZ};
pub use snap::{division_name, SnapGrid, SNAP_DIVISIONS, STRAIGHT_DIVISIONS, TRIPLET_DIVISIONS};
pub use snap_note::{
    add_beats, effective_divisions, min_subdivision_beats, snap_edge, snap_note, snap_resized,
    step_on_grid, Edge, SnapOpts,
};
pub use stroke::{collapse_strokes, stroke_info, StrokeError, MIN_STROKE_NOTE_TICKS, STROKE_TICKS};
pub use state::{clamp_levels, TrackMix, UiState, ViewState, GAMMA_RANGE, LEVELS_MIN_GAP, Q_RANGE, SPEED_RANGE};
pub use tempo::{BeatKind, BeatLine, NoteTimes, TempoMap};
pub use tracks::{audible_tracks, next_note_id, shift_track};
pub use wire::read_over;
pub use undo::{SavedHistory, UndoPolicy, UndoStack, DEFAULT_UNDO_LIMIT};
