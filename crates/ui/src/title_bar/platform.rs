//! Every platform difference of the title bar. macOS keeps its decorations (winit cannot start a resize
//! there): the content extends under a transparent title bar, and the native buttons stay.

use egui::ViewportBuilder;

/// Whether the bar draws the caption buttons and resize zones itself.
pub const DRAWS_CHROME: bool = !cfg!(target_os = "macos");

/// Room for the native buttons on the left.
pub const LEFT_INSET: f32 = if DRAWS_CHROME { 0.0 } else { 72.0 };

/// Window options the title bar needs.
pub fn decorate(viewport: ViewportBuilder) -> ViewportBuilder {
    if DRAWS_CHROME {
        viewport.with_decorations(false)
    } else {
        viewport.with_fullsize_content_view(true).with_titlebar_shown(false).with_title_shown(false)
    }
}
