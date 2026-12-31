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

/// Opens the system's window menu: as Alt+Space does, or at `at` (window points). Windows only.
#[cfg(windows)]
pub fn window_menu(ctx: &egui::Context, at: Option<egui::Pos2>) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, SC_KEYMENU, WM_SYSCOMMAND};
    /// Undocumented but long stable: the window menu at a screen position, its entries set for the window's state.
    const WM_POPUPSYSTEMMENU: u32 = 0x0313;
    let origin = ctx.input(|i| i.viewport().inner_rect.map(|r| r.min.to_vec2()));
    // Posted, not called: the menu runs its own message loop, which must not start within a frame.
    // SAFETY: plain messages to this thread's active window; a null handle is refused by the system.
    unsafe {
        let window = GetActiveWindow();
        match at.zip(origin) {
            Some((at, origin)) => {
                let px = (at + origin) * ctx.pixels_per_point();
                let packed = (px.x.round() as i32 & 0xffff) | ((px.y.round() as i32) << 16);
                PostMessageW(window, WM_POPUPSYSTEMMENU, 0, packed as isize);
            }
            None => {
                PostMessageW(window, WM_SYSCOMMAND, SC_KEYMENU as usize, ' ' as isize);
            }
        }
    }
}

#[cfg(not(windows))]
pub fn window_menu(_: &egui::Context, _: Option<egui::Pos2>) {}

/// The missing left, right and bottom borders, one physical pixel (`px` points) wide. The shadow pushes the
/// last row of the client area off the window: the bottom one sits above it.
pub fn border(window: Rect, px: f32) -> [Rect; 3] {
    let Rect { min, max } = window;
    [Rect::from_min_max(min, pos2(min.x + px, max.y)), Rect::from_min_max(pos2(max.x - px, min.y), max), Rect::from_min_max(pos2(min.x, max.y - 2.0 * px), pos2(max.x, max.y - px))]
}

#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/ui/title_bar/platform.rs"]
mod tests;
