//! egui widgets of FretScribe. Every timeline widget shares one `TimelineView`.

pub mod grid;
pub mod kit;
pub mod nav;
pub mod note_editor;
pub mod note_grid;
pub mod overview;
pub mod popups;
pub mod repeats;
pub mod spectro;
pub mod staff_view;
pub mod tab_view;
pub mod tabs;
pub mod theme;
pub mod title_bar;
pub mod toolbar_layout;
pub mod tracks;
pub mod view;

pub use grid::{GridEvent, GridOverlay, GridStyle, HeaderData};
pub use nav::{NavContext, NavRegions, ViewController, ViewTuning};
pub use note_grid::NoteGrid;
pub use overview::{ZoomStep, OverviewEvent, OverviewOutput, OverviewStyle, OverviewTimeline};
pub use spectro::{GhostShape, HitZone, SpectroCache, SpectroEvent, SpectroOutput, SpectroStyle, SpectrogramView, WaveformView};
pub use staff_view::{StaffOutput, StaffStyle, StaffView, StaffViewEvent};
pub use tab_view::{TabEdit, TabOutput, TabPrefs, TabStyle, TabView, TabViewEvent, TabViewState};
pub use tracks::{LaneOptions, LaneSource, TrackEvent, TrackLanes, TrackLanesState};
pub use view::{PitchView, RegionSelection, TimelineView};
