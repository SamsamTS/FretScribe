use fretscribe_core::repeat::{RepeatOverlap, SigFix, SourceCopies};
use fretscribe_core::{EditError, NotePolicy, Project, ProjectEdit, Propagation, TimeSignature};

/// What the user asked for. The widget never touches the project; the app applies the event with
/// `apply` and pushes the returned edit on its `UndoStack`.
#[derive(Clone, Debug, PartialEq)]
pub enum GridEvent {
    /// `ripple` (Ctrl) takes the following barlines along.
    MeasureMoved {
        index: usize,
        new_start_sec: f64,
        ripple: bool,
        policy: NotePolicy,
    },
    /// From the header number: `extend` selects from the last clicked measure to this one.
    MeasureSelected {
        index: usize,
        extend: bool,
    },
    MeasureLoopRequested(usize),
    SeekRequested(f64),
    TempoApplied {
        index: usize,
        bpm: f64,
        propagate: bool,
        policy: NotePolicy,
    },
    TimeSigApplied {
        index: usize,
        sig: TimeSignature,
        propagate: bool,
        policy: NotePolicy,
    },
    LetRingToggled {
        index: usize,
        on: bool,
        propagate: bool,
    },
    LockToggled {
        index: usize,
        on: bool,
        propagate: bool,
    },
    InsertMeasure {
        index: usize,
        policy: NotePolicy,
    },
    DeleteMeasure {
        index: usize,
        policy: NotePolicy,
    },
    SplitMeasure {
        index: usize,
        at_beat: f64,
    },
    /// Merges measures `index` and `index + 1`.
    MergeMeasures {
        index: usize,
    },
    /// Writes the measures `from`, `times` over, as copies from `at` on.
    CopyMeasures {
        at: usize,
        from: Vec<usize>,
        times: usize,
    },
    ExpandCopies {
        index: usize,
        count: usize,
    },
    ClearMeasures {
        index: usize,
        count: usize,
    },
    /// From a copy's `↻` number: show the measure it repeats.
    MeasureRevealRequested(usize),
    /// The point on the barline of measure `index` is removed (applied by the app).
    PointCleared {
        index: usize,
    },
}

/// What the user confirmed or chose, after an `apply` failed for lack of it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Answers {
    /// `EditError::NeedsConfirmation`.
    pub delete_notes: bool,
    /// `EditError::RepeatConflict`.
    pub overlap: Option<RepeatOverlap>,
    /// `EditError::SignatureMismatch`.
    pub signature: Option<SigFix>,
    /// `EditError::HasCopies`.
    pub copies: Option<SourceCopies>,
}

impl GridEvent {
    /// `None` for events that do not edit the project.
    pub fn apply(&self, project: &mut Project, answers: Answers) -> Option<Result<ProjectEdit, EditError>> {
        Some(match *self {
            Self::MeasureMoved { index, new_start_sec, ripple, policy } => project.move_measure_start(index, new_start_sec, ripple, policy),
            Self::TempoApplied { index, bpm, propagate, policy } => project.set_tempo_scoped(index, bpm, Propagation::identical_if(propagate), policy),
            Self::TimeSigApplied { index, sig, propagate, policy } => project.set_time_sig_scoped(index, sig, Propagation::identical_if(propagate), policy),
            Self::LetRingToggled { index, on, propagate } => project.set_let_ring(index, on, propagate),
            Self::LockToggled { index, on, propagate } => project.set_locked(index, on, propagate),
            Self::InsertMeasure { index, policy } => project.insert_measure(index, policy),
            Self::DeleteMeasure { index, policy } => project.delete_source_measure(index, policy, answers.delete_notes, answers.copies),
            Self::SplitMeasure { index, at_beat } => project.split_measure(index, at_beat),
            Self::MergeMeasures { index } => project.merge_measures(index),
            Self::CopyMeasures { at, ref from, times } => project.copy_measures(at, from, times, answers.overlap, answers.signature),
            Self::ExpandCopies { index, count } => project.expand_copies(index, count),
            Self::ClearMeasures { index, count } => project.clear_measures(index, count, answers.copies),
            Self::MeasureSelected { .. } | Self::MeasureLoopRequested(_) | Self::SeekRequested(_) | Self::MeasureRevealRequested(_) | Self::PointCleared { .. } => return None,
        })
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/ui/grid/event.rs"]
mod tests;
