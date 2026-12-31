//! The window's title row on a window without system decorations: app icon, tab strip, drag area and caption
//! buttons, plus the resize zones. Tabs go in and requests come out (the host owns the list); the window
//! commands (move, resize, minimise, maximise, close, fullscreen, title) are sent from here.

mod platform;
mod resize;
mod strip;

use egui::emath::GuiRounding;
use egui::{pos2, vec2, Color32, Context, CursorIcon, Id, Key, Modifiers, Panel, PointerButton, Rect, Response, Role, Sense, Shape, Stroke, StrokeKind, Ui, ViewportCommand, WidgetInfo};

use crate::kit::Tip as _;
use crate::tabs::TabId;
use crate::theme;
pub use platform::decorate;

const HEIGHT: f32 = 40.0;
const CAPTION_W: f32 = 46.0;
/// Windows 11's caption buttons are shorter than a row with tabs, and sit at its top.
const CAPTION_H: f32 = 30.0;
/// Always left free of tabs, to move the window by.
const DRAG_MIN_W: f32 = 96.0;
const ICON_W: f32 = 40.0;

pub struct TabItem<'a> {
    pub id: TabId,
    pub title: &'a str,
    /// Shown on hover: the full name or path.
    pub tooltip: &'a str,
    pub unsaved: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabEvent {
    Select(TabId),
    Next,
    Previous,
    New,
    Close(TabId),
    CloseOthers(TabId),
    CloseRight(TabId),
    /// Reorder: the tab goes to this position.
    Move(TabId, usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Caption {
    Minimize,
    Maximize,
    Close,
}

/// Shows the bar as the top panel of `ui`, the window's root (call before any other panel). `app` ends the window title, after the active
/// tab's.
pub fn show(ui: &mut Ui, app: &str, tabs: &[TabItem], active: TabId) -> Vec<TabEvent> {
    let ctx = &ui.ctx().clone();
    let mut events = Vec::new();
    shortcuts(ctx, active, &mut events);
    sync_title(ctx, app, tabs, active);
    let frame = egui::Frame::new().fill(theme::TITLE_BAR_BG);
    Panel::top("title_bar").exact_size(HEIGHT).frame(frame).show_separator_line(false).show(ui, |ui| {
        let bar = ui.max_rect();
        // Underneath everything, so that every free spot of the row moves the window.
        drag_area(ui, bar);
        let icon = Rect::from_min_size(pos2(bar.left() + platform::LEFT_INSET, bar.top()), vec2(ICON_W, HEIGHT));
        let mip = egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR };
        // The PNG: the SVG renderer drops the logo's letters.
        let r = bar_button(ui, icon, ui.scope_id().with("app_icon"), "Window menu");
        if r.clicked() || r.secondary_clicked() {
            platform::window_menu(ctx, None);
        }
        egui::Image::new(egui::include_image!("../../assets/logo/icon.png")).texture_options(mip).paint_at(ui, Rect::from_center_size(icon.center(), vec2(18.0, 18.0)));
        let captions_w = if platform::DRAWS_CHROME { 3.0 * CAPTION_W } else { 0.0 };
        let right = bar.right() - captions_w;
        let strip = Rect::from_min_max(pos2(icon.right(), bar.top()), pos2((right - DRAG_MIN_W).max(icon.right()), bar.bottom()));
        strip::show(ui, strip, tabs, active, &mut events);
        if platform::DRAWS_CHROME {
            captions(ui, Rect::from_min_max(pos2(right, bar.top()), bar.max));
        }
    });
    if platform::DRAWS_CHROME {
        resize_zones(ctx);
        if platform::needs_border() && window_state(ctx) == (false, false) {
            window_border(ctx);
        }
    }
    events
}

fn shortcuts(ctx: &Context, active: TabId, events: &mut Vec<TabEvent>) {
    let (event, fullscreen) = ctx.input_mut(|i| {
        let mut key = |m, k| i.consume_key(m, k);
        // `consume_key` ignores an extra Shift: the shifted chord comes first.
        let event = if key(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab) {
            Some(TabEvent::Previous)
        } else if key(Modifiers::CTRL, Key::Tab) {
            Some(TabEvent::Next)
        } else if key(Modifiers::COMMAND, Key::N) {
            Some(TabEvent::New)
        } else {
            key(Modifiers::COMMAND, Key::W).then_some(TabEvent::Close(active))
        };
        (event, key(Modifiers::NONE, Key::F11))
    });
    if matches!(event, Some(TabEvent::Next | TabEvent::Previous)) {
        // egui also takes Ctrl+Tab as "focus the next widget": park the focus on an id no widget has.
        ctx.memory_mut(|m| m.request_focus(Id::unique("title_bar_no_focus")));
    }
    events.extend(event);
    if fullscreen {
        set_fullscreen(ctx, !window_state(ctx).1);
    }
}

fn sync_title(ctx: &Context, app: &str, tabs: &[TabItem], active: TabId) {
    let Some(tab) = tabs.iter().find(|t| t.id == active) else { return };
    let title = format!("{} - {app}", tab.title);
    let id = Id::unique("title_bar_window_title");
    if ctx.data(|d| d.get_temp::<String>(id)).as_ref() != Some(&title) {
        ctx.data_mut(|d| d.insert_temp(id, title.clone()));
        ctx.send_viewport_cmd(ViewportCommand::Title(title));
    }
}

/// Hands the pointer to the system for a move or resize. The system may keep the button release to itself,
/// so egui forgets the pointer now: it is back with the next mouse event, with nothing held or dragged.
fn hand_over(ctx: &Context, command: ViewportCommand) {
    ctx.send_viewport_cmd(command);
    ctx.stop_dragging();
    ctx.input_mut(|i| i.pointer = Default::default());
}

/// `(maximized, fullscreen)`.
fn window_state(ctx: &Context) -> (bool, bool) {
    ctx.input(|i| (i.viewport().maximized.unwrap_or(false), i.viewport().fullscreen.unwrap_or(false)))
}

fn toggle_maximized(ctx: &Context) {
    let (maximized, fullscreen) = window_state(ctx);
    if fullscreen {
        set_fullscreen(ctx, false);
    } else {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    }
}

fn set_fullscreen(ctx: &Context, on: bool) {
    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(on));
    if platform::DRAWS_CHROME {
        // egui-winit re-evaluates the Windows drop shadow only here; left on in fullscreen, it shifts the
        // picture down by 1 px.
        ctx.send_viewport_cmd(ViewportCommand::Decorations(false));
    }
}

fn drag_area(ui: &mut Ui, rect: Rect) {
    let r = ui.interact(rect, ui.scope_id().with("drag_area"), Sense::click_and_drag());
    let fullscreen = window_state(ui.ctx()).1;
    if let Some(at) = r.interact_pointer_pos().filter(|_| r.secondary_clicked()) {
        platform::window_menu(ui.ctx(), Some(at));
    } else if crate::kit::double_clicked(&r) && !fullscreen {
        toggle_maximized(ui.ctx());
    } else if r.drag_started_by(PointerButton::Primary) && !fullscreen {
        // On drag start, not on press, which would swallow the double click.
        hand_over(ui.ctx(), ViewportCommand::StartDrag);
    }
}

/// A button of the bar. It senses drags too, so that dragging from it does not move the window.
fn bar_button(ui: &mut Ui, rect: Rect, id: Id, label: &str) -> Response {
    let r = ui.interact(rect, id, Sense::click_and_drag());
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    r
}

fn captions(ui: &mut Ui, rect: Rect) {
    let ctx = ui.ctx().clone();
    let (maximized, fullscreen) = window_state(&ctx);
    let dimmed = ctx.input(|i| i.viewport().focused == Some(false));
    for (n, button) in [Caption::Minimize, Caption::Maximize, Caption::Close].into_iter().enumerate() {
        let rect = Rect::from_min_size(pos2(rect.left() + n as f32 * CAPTION_W, rect.top()), vec2(CAPTION_W, CAPTION_H));
        let restore = button == Caption::Maximize && (maximized || fullscreen);
        let label = match button {
            Caption::Minimize => "Minimize",
            Caption::Maximize if restore => "Restore Down",
            Caption::Maximize => "Maximize",
            Caption::Close => "Close",
        };
        let r = bar_button(ui, rect, ui.scope_id().with(("caption", n)), label);
        let hot = r.hovered() || r.is_pointer_button_down_on();
        let mut ink = if dimmed && !hot { theme::HINT.gamma_multiply(0.6) } else { theme::TEXT };
        if hot {
            let pressed = r.is_pointer_button_down_on();
            let bg = match button {
                Caption::Close => {
                    ink = Color32::WHITE;
                    theme::CAPTION_CLOSE.gamma_multiply(if pressed { 0.9 } else { 1.0 })
                }
                _ if pressed => theme::BORDER_STRONG,
                _ => theme::BORDER,
            };
            ui.painter().rect_filled(rect, 0.0, bg);
        }
        paint_caption(ui, button, restore, rect, Stroke::new(1.0_f32, ink));
        if r.tip(label).clicked() {
            match button {
                Caption::Minimize => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
                Caption::Maximize => toggle_maximized(&ctx),
                Caption::Close => ctx.send_viewport_cmd(ViewportCommand::Close),
            }
        }
    }
}

/// Windows 11's thin 10 px glyphs.
fn paint_caption(ui: &Ui, button: Caption, restore: bool, rect: Rect, stroke: Stroke) {
    let p = ui.painter();
    let c = rect.center().round_to_pixel_center(ui.ctx().pixels_per_point());
    let at = |x: f32, y: f32| c + vec2(x, y);
    match button {
        Caption::Minimize => drop(p.line_segment([at(-5.0, 0.0), at(5.0, 0.0)], stroke)),
        Caption::Maximize if restore => {
            p.rect_stroke(Rect::from_min_max(at(-5.0, -3.0), at(3.0, 5.0)), 1.5, stroke, StrokeKind::Middle);
            p.add(Shape::line(vec![at(-3.0, -3.0), at(-3.0, -5.0), at(5.0, -5.0), at(5.0, 3.0), at(3.0, 3.0)], stroke));
        }
        Caption::Maximize => drop(p.rect_stroke(Rect::from_min_max(at(-5.0, -5.0), at(5.0, 5.0)), 1.5, stroke, StrokeKind::Middle)),
        Caption::Close => {
            p.line_segment([at(-5.0, -5.0), at(5.0, 5.0)], stroke);
            p.line_segment([at(-5.0, 5.0), at(5.0, -5.0)], stroke);
        }
    }
}

fn window_border(ctx: &Context) {
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Debug, Id::unique("window_border")));
    for rect in platform::border(ctx.viewport_rect(), 1.0 / ctx.pixels_per_point()) {
        painter.rect_filled(rect, 0.0, theme::WINDOW_BORDER);
    }
}

/// One foreground area per zone, so that they win over whatever is below.
fn resize_zones(ctx: &Context) {
    let (maximized, fullscreen) = window_state(ctx);
    let pressed = ctx.input(|i| i.pointer.primary_pressed());
    for (n, (direction, rect)) in resize::zones(ctx.viewport_rect(), maximized || fullscreen).enumerate() {
        let id = Id::unique(("resize_zone", n));
        let area = egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(rect.min).constrain(false).fade_in(false);
        let shown = area.show(ctx, |ui| {
            ui.set_clip_rect(ctx.viewport_rect());
            ui.allocate_exact_size(rect.size(), Sense::click_and_drag()).1
        });
        ctx.move_to_top(shown.response.layer_id);
        let r = shown.inner.on_hover_and_drag_cursor(cursor(direction));
        if pressed && r.is_pointer_button_down_on() {
            hand_over(ctx, ViewportCommand::BeginResize(direction));
        }
    }
}

fn cursor(direction: egui::ResizeDirection) -> CursorIcon {
    use egui::ResizeDirection as D;
    match direction {
        D::North => CursorIcon::ResizeNorth,
        D::South => CursorIcon::ResizeSouth,
        D::East => CursorIcon::ResizeEast,
        D::West => CursorIcon::ResizeWest,
        D::NorthEast => CursorIcon::ResizeNorthEast,
        D::SouthEast => CursorIcon::ResizeSouthEast,
        D::NorthWest => CursorIcon::ResizeNorthWest,
        D::SouthWest => CursorIcon::ResizeSouthWest,
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/ui/title_bar/headless.rs"]
mod headless;
