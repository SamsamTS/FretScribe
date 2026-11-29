//! Every platform difference of the title bar. macOS keeps its decorations (winit cannot start a resize
//! there): the content extends under a transparent title bar, and the native buttons stay.

use std::sync::OnceLock;

use egui::{pos2, Rect, ViewportBuilder};

/// Whether the bar draws the caption buttons and resize zones itself.
pub const DRAWS_CHROME: bool = !cfg!(target_os = "macos");

/// Room for the native buttons on the left.
pub const LEFT_INSET: f32 = if DRAWS_CHROME { 0.0 } else { 78.0 };

/// Window options the title bar needs.
pub fn decorate(viewport: ViewportBuilder) -> ViewportBuilder {
    if DRAWS_CHROME {
        viewport.with_decorations(false)
    } else {
        viewport.with_fullsize_content_view(true).with_titlebar_shown(false).with_title_shown(false)
    }
}

/// Windows 10 only shows the top border of this window: the shadow's client area covers the other three.
/// Windows 11 draws its own over it. Asked once (`ver`: std has no version query).
pub fn needs_border() -> bool {
    static NEEDS: OnceLock<bool> = OnceLock::new();
    *NEEDS.get_or_init(|| windows_build().is_some_and(|b| b < 22000))
}

#[cfg(windows)]
fn windows_build() -> Option<u32> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("cmd").args(["/c", "ver"]).creation_flags(CREATE_NO_WINDOW).output().ok()?;
    parse_build(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(not(windows))]
fn windows_build() -> Option<u32> {
    None
}

/// The build in `ver`'s output, whatever its language: `... [Version 10.0.19045.5011]`.
#[cfg(any(windows, test))]
fn parse_build(ver: &str) -> Option<u32> {
    ver.split_once("10.0.")?.1.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
}

/// The missing left, right and bottom borders, one physical pixel (`px` points) wide. The shadow pushes the
/// last row of the client area off the window: the bottom one sits above it.
pub fn border(window: Rect, px: f32) -> [Rect; 3] {
    let Rect { min, max } = window;
    [
        Rect::from_min_max(min, pos2(min.x + px, max.y)),
        Rect::from_min_max(pos2(max.x - px, min.y), max),
        Rect::from_min_max(pos2(min.x, max.y - 2.0 * px), pos2(max.x, max.y - px)),
    ]
}

#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/ui/title_bar/platform.rs"]
mod tests;
