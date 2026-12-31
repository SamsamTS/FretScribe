//! Note editing: pure planning of gestures and commands (no egui types) and the egui layer on top.

mod action;
mod buttons;
mod clip;
mod draw;
mod editor;
#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/ui/note_editor/editor_tests.rs"]
mod editor_tests;
mod exact;
mod grace_entry;
mod input;
mod keymap;
mod modify;
mod overlay;
mod select;
#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/ui/note_editor/testkit.rs"]
mod testkit;

pub use action::{apply, ActionError, Applied, NoteAction};
pub use buttons::{action_buttons, header_tools, show_action_row, ActionButton, GROUPS, HINT};
pub use clip::Clipboard;
pub use draw::{
    commit_creation, feedback, ghost_of, interval_label, plan_aim, plan_chain, plan_draw, plan_extend, plan_slide_end, valid_kinds, Creation, DrawFeedback, DrawPlan, LinkAim, LinkStart, NewNote, Pt,
    Ref, Sticky,
};
pub use editor::{Button, Cycle, Effect, Env, Input, Mods, NoteEditor, Sample};
pub use exact::{apply_exact, fields_for, ExactError, ExactFields};
pub use grace_entry::{EntryKey, EntryStep, GraceEntry};
pub use input::{collect, Collected, SourcePointer};
pub use keymap::{KeyChord, Keymap, KeymapError};
pub use modify::{apply_changes, ghost_of_changes, is_noop, plan_move, plan_resize, preview_changes, NoteChange};
pub use overlay::paint as paint_overlay;
pub use select::{marquee_hits, time_order, Selection};

use fretscribe_core::{Project, SnapGrid, SnapOpts, TempoMap};

/// Everything a plan needs; `project` and `tempo` must describe the same state.
#[derive(Clone, Copy)]
pub struct EditCtx<'a> {
    pub project: &'a Project,
    pub tempo: &'a TempoMap,
    pub grid: &'a SnapGrid,
    pub px_per_sec: f64,
    pub threshold_px: f64,
    /// Plans do not snap (the nudge commands move by whole grid steps).
    pub no_snap: bool,
}

impl<'a> EditCtx<'a> {
    pub(crate) fn opts(&self, sticky: Sticky) -> SnapOpts<'a> {
        let mut opts = SnapOpts::new(self.grid, self.threshold_px, self.px_per_sec);
        opts.disabled = self.no_snap;
        (opts.sticky_start, opts.sticky_end) = sticky;
        opts
    }
}
