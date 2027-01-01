use fretscribe_core::repeat::{RepeatOverlap, Side};
use fretscribe_core::{EditError, NotePolicy, Project, ProjectEdit, Propagation, TimeSignature};

/// What the user asked for. The widget never touches the project; the app applies the event with
/// `apply` and pushes the returned edit on its `UndoStack`.
#[derive(Clone, Copy, Debug, PartialEq)]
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
    /// Opens a repeat, or removes the one starting here.
    RepeatStartToggled {
        index: usize,
        on: bool,
    },
    /// Closes, recounts or (`None`) removes a repeat.
    RepeatEndChanged {
        index: usize,
        plays: Option<u8>,
    },
    PassToggled {
        index: usize,
        pass: u8,
        on: bool,
    },
    EndingAdded {
        index: usize,
        side: Side,
    },
    EndingRemoved {
        index: usize,
    },
    /// From a copy's `↻` button: show the measure it repeats.
    MeasureRevealRequested(usize),
    /// The point on the barline of measure `index` is removed (applied by the app).
    PointCleared {
        index: usize,
    },
}

impl GridEvent {
    /// `None` for events that do not edit the project. A delete that would remove notes fails with
    /// `EditError::NeedsConfirmation` unless `delete_confirmed`;
    /// `overlap` answers a `RepeatConflict`.
    pub fn apply(self, project: &mut Project, delete_confirmed: bool, overlap: Option<RepeatOverlap>) -> Option<Result<ProjectEdit, EditError>> {
        Some(match self {
            Self::MeasureMoved { index, new_start_sec, ripple, policy } => project.move_measure_start(index, new_start_sec, ripple, policy),
            Self::TempoApplied { index, bpm, propagate, policy } => project.set_tempo_scoped(index, bpm, Propagation::identical_if(propagate), policy),
            Self::TimeSigApplied { index, sig, propagate, policy } => project.set_time_sig_scoped(index, sig, Propagation::identical_if(propagate), policy),
            Self::LetRingToggled { index, on, propagate } => project.set_let_ring(index, on, propagate),
            Self::LockToggled { index, on, propagate } => project.set_locked(index, on, propagate),
            Self::InsertMeasure { index, policy } => project.insert_measure(index, policy),
            Self::DeleteMeasure { index, policy } => project.delete_measure(index, policy, delete_confirmed),
            Self::SplitMeasure { index, at_beat } => project.split_measure(index, at_beat),
            Self::MergeMeasures { index } => project.merge_measures(index),
            Self::RepeatStartToggled { index, on } => project.set_repeat_start(index, on),
            Self::RepeatEndChanged { index, plays } => project.set_repeat_end(index, plays, overlap),
            Self::PassToggled { index, pass, on } => project.set_pass(index, pass, on, overlap),
            Self::EndingAdded { index, side } => project.add_ending(index, side, overlap),
            Self::EndingRemoved { index } => project.remove_ending(index, delete_confirmed),
            Self::MeasureSelected { .. } | Self::MeasureLoopRequested(_) | Self::SeekRequested(_) | Self::MeasureRevealRequested(_) | Self::PointCleared { .. } => return None,
        })
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/ui/grid/event.rs"]
mod tests;
