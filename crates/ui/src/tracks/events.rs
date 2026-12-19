use fretscribe_core::TrackRole;

/// Requests for the app to apply; the widgets never mutate the project.
#[derive(Clone, Debug, PartialEq)]
pub enum TrackEvent {
    VolumeChanged {
        id: u64,
        volume: f32,
    },
    MuteToggled(u64),
    SoloToggled {
        id: u64,
        exclusive: bool,
    },
    CollapseToggled(u64),
    OffsetChanged {
        id: u64,
        offset_sec: f64,
        move_notes: bool,
    },
    RenameRequested {
        id: u64,
        name: String,
    },
    RemoveRequested(u64),
    ReorderRequested {
        id: u64,
        new_index: usize,
    },
    SyncRequested(u64),
    SetReference(u64),
    SetSource(u64),
    RoleChanged {
        id: u64,
        role: TrackRole,
    },
    UseForBeatsChanged {
        id: u64,
        on: bool,
    },
    AddTrackRequested,
    /// Left click on a waveform.
    SeekRequested(f64),
    /// A command of the source track's tool grid, for the note editor.
    NoteAction(crate::note_editor::NoteAction),
    /// Right-drag on a lane created, moved or resized the region (`None`: cleared).
    RegionChanged(Option<crate::view::RegionSelection>),
    /// Bracket the `OffsetChanged` events of one drag so the app can make it a single undo step.
    OffsetDragBegan(u64),
    OffsetDragEnded(u64),
    /// The drag was called off: its changes are to be reverted.
    OffsetDragCancelled,
    /// A chord or key typed over the units at `spans` (audio time); empty text: back to the analysed one.
    HarmonyEdit {
        keys: bool,
        spans: Vec<(f64, f64)>,
        text: String,
    },
}
