//! The popup kit: one open-stack for nested popups, menu items, popovers, modals, dialog buttons, tooltips
//! and toasts. Colours and sizes come from `theme`; `kit` re-exports everything.
//!
//! egui keeps one open popup in memory; this stack keeps a chain instead. A popup toggled while another is being
//! drawn becomes its child. A click closes every popup above the deepest one (or its anchor) that contains it,
//! Escape closes the topmost only (a focused text field keeps its Escape).

use egui::{pos2, vec2, Align, Align2, Color32, Context, CornerRadius, FontId, Frame, Id, Key, Layout, Modifiers, Order, Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2};

use crate::kit;
use crate::theme::{self, px};

#[derive(Clone, Default)]
struct Stack {
    open: Vec<Entry>,
    drawing: Vec<Id>,
    /// Items of the topmost popup: this frame's and the last frame's (for arrow keys).
    items: Vec<Id>,
    last_items: Vec<Id>,
}

#[derive(Clone)]
struct Entry {
    id: Id,
    rect: Rect,
    anchor: Rect,
    layer: Option<egui::LayerId>,
}

fn with<R>(ctx: &Context, f: impl FnOnce(&mut Stack) -> R) -> R {
    ctx.data_mut(|d| f(d.get_temp_mut_or_default::<Stack>(Id::unique("kit_popup_stack"))))
}

pub fn is_open(ctx: &Context, id: Id) -> bool {
    with(ctx, |s| s.open.iter().any(|e| e.id == id))
}

pub fn any_open(ctx: &Context) -> bool {
    with(ctx, |s| !s.open.is_empty())
}

/// Opens `id` (as a child of the popup being drawn, if any), or closes it and its children.
pub fn toggle(ctx: &Context, id: Id) {
    if is_open(ctx, id) {
        close(ctx, id);
    } else {
        open(ctx, id);
    }
}

pub fn open(ctx: &Context, id: Id) {
    with(ctx, |s| {
        if s.open.iter().any(|e| e.id == id) {
            return;
        }
        let keep = s.drawing.last().and_then(|p| s.open.iter().position(|e| e.id == *p)).map_or(0, |i| i + 1);
        s.open.truncate(keep);
        s.open.push(Entry { id, rect: Rect::NOTHING, anchor: Rect::NOTHING, layer: None });
    });
}

/// Closes `id` and every popup opened from it.
pub fn close(ctx: &Context, id: Id) {
    with(ctx, |s| {
        if let Some(i) = s.open.iter().position(|e| e.id == id) {
            s.open.truncate(i);
        }
    });
}

pub fn close_all(ctx: &Context) {
    with(ctx, |s| s.open.clear());
    egui::Popup::close_all(ctx);
}

/// Start of a pass: outside clicks, Escape and the arrow keys of the topmost menu.
pub(crate) fn begin_pass(ctx: &Context) {
    let click = ctx.input(|i| i.pointer.interact_pos().filter(|_| i.pointer.any_click()));
    let typing = kit::typing(ctx);
    let (top, items, depth) = with(ctx, |s| {
        s.drawing.clear();
        s.last_items = std::mem::take(&mut s.items);
        if let Some(p) = click {
            let keep = s.open.iter().rposition(|e| e.rect.contains(p) || e.anchor.contains(p)).map_or(0, |i| i + 1);
            s.open.truncate(keep);
        }
        (s.open.last().map(|e| e.id), s.last_items.clone(), s.open.len())
    });
    let Some(top) = top else { return };
    if typing {
        return;
    }
    let key = |k| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
    if key(Key::Escape) || (depth > 1 && key(Key::ArrowLeft)) {
        close(ctx, top);
        return;
    }
    let step = if key(Key::ArrowDown) {
        1
    } else if key(Key::ArrowUp) {
        -1
    } else {
        0
    };
    if step != 0 && !items.is_empty() {
        let focused = ctx.memory(|m| m.focused()).and_then(|f| items.iter().position(|i| *i == f));
        let n = items.len() as isize;
        let next = focused.map_or(if step > 0 { 0 } else { n - 1 }, |f| (f as isize + step).rem_euclid(n));
        ctx.memory_mut(|m| m.request_focus(items[next as usize]));
    }
}

/// The wheel over a popup or the messages scrolls them, not the lanes underneath.
fn keep_wheel(r: &Response) {
    if r.contains_pointer() {
        crate::nav::own_plain_wheel(&r.ctx, r.rect);
    }
}

/// Runs `show` while `id` is open, as the popup being drawn, and records where it went.
fn tracked<R>(ctx: &Context, id: Id, anchor: Rect, show: impl FnOnce() -> Option<egui::InnerResponse<R>>) -> Option<egui::InnerResponse<R>> {
    if !is_open(ctx, id) {
        return None;
    }
    with(ctx, |s| s.drawing.push(id));
    let shown = show();
    if let Some(shown) = &shown {
        keep_wheel(&shown.response);
    }
    with(ctx, |s| {
        s.drawing.pop();
        if let (Some(shown), Some(e)) = (&shown, s.open.iter_mut().find(|e| e.id == id)) {
            (e.rect, e.anchor, e.layer) = (shown.response.rect, anchor, Some(shown.response.layer_id));
        }
    });
    shown
}

/// Shows `contents` in `frame` under `anchor` (right-aligned with `right`) while `id` is open in the stack.
fn show_at<R>(ctx: &Context, layer: egui::LayerId, id: Id, anchor: Rect, right: bool, frame: Frame, contents: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let (start, end) = if right { (egui::RectAlign::BOTTOM_END, egui::RectAlign::TOP_END) } else { (egui::RectAlign::BOTTOM_START, egui::RectAlign::TOP_START) };
    let alternatives = [end];
    let popup = egui::Popup::new(id, ctx.clone(), anchor, layer).open(true).align(start).align_alternatives(&alternatives).gap(4.0);
    tracked(ctx, id, anchor, || popup.layout(Layout::top_down(Align::Min)).frame(frame).show(contents)).map(|s| s.inner)
}

/// A painter on a layer of `order` that popups and modals cover: the layer is registered like a pass-through
/// area. (egui draws an unregistered layer after every area of its order, so over any popup or modal.)
pub fn overlay_painter(ctx: &Context, order: Order, id: Id) -> egui::Painter {
    let layer = egui::LayerId::new(order, id);
    let rect = ctx.content_rect();
    let state = egui::AreaState { pivot_pos: Some(rect.min), size: Some(rect.size()), interactable: false, ..Default::default() };
    ctx.memory_mut(|m| m.areas_mut().set_state(layer, state));
    ctx.layer_painter(layer)
}

/// A popup of custom shape (any frame) at `pos` while `id` is open in the stack; `anchor` is the rect that opened it.
pub fn show_area<R>(ctx: &Context, id: Id, pos: egui::Pos2, anchor: Rect, contents: impl FnOnce(&mut Ui) -> R) -> Option<egui::InnerResponse<R>> {
    tracked(ctx, id, anchor, || Some(egui::Area::new(id).order(Order::Foreground).fixed_pos(pos).show(ctx, contents)))
}

/// Closes the popup being drawn (from inside it) and its children.
pub fn close_current(ctx: &Context) {
    if let Some(id) = with(ctx, |s| s.drawing.last().copied()) {
        close(ctx, id);
    }
}

/// A right-click menu of `response` at the pointer: [`Item`]s in the popup frame. An item closes it with
/// [`close_current`].
pub fn context_menu<R>(response: &Response, contents: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let ctx = &response.ctx;
    let id = response.id.with("kit_context_menu");
    if response.secondary_clicked() && !kit::clicks_swallowed(ctx) {
        if let Some(p) = response.interact_pointer_pos() {
            close_all(ctx);
            open(ctx, id);
            ctx.data_mut(|d| d.insert_temp(id.with("at"), Rect::from_min_size(p, Vec2::ZERO)));
        }
    }
    let at = ctx.data(|d| d.get_temp::<Rect>(id.with("at")))?;
    menu_at(ctx, response.layer_id, id, at, false, 0.0, contents)
}

/// A plain popup (any widgets) in the popup frame.
pub fn popup<R>(ui: &Ui, id: Id, anchor: &Response, right: bool, contents: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    show_at(ui.ctx(), anchor.layer_id, id, anchor.rect, right, theme::popup_frame(ui.ctx()), |ui| {
        ui.set_min_width(anchor.rect.width() - 2.0 * f32::from(theme::POPUP_PAD));
        contents(ui)
    })
}

const MENU_MIN: f32 = 180.0;
const MENU_MAX: f32 = 320.0;

/// A menu of [`Item`]s: as wide as its widest item (180 to 320, at least `min_width`), measured on every frame.
pub fn menu<R>(ui: &Ui, id: Id, anchor: &Response, right: bool, min_width: f32, contents: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    menu_at(ui.ctx(), anchor.layer_id, id, anchor.rect, right, min_width, contents)
}

fn menu_at<R>(ctx: &Context, layer: egui::LayerId, id: Id, anchor: Rect, right: bool, min_width: f32, contents: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let width_id = id.with("width");
    show_at(ctx, layer, id, anchor, right, theme::popup_frame(ctx), |ui| {
        let lo = MENU_MIN.max(min_width);
        let used = ui.data(|d| d.get_temp::<f32>(width_id)).unwrap_or(lo);
        ui.set_width(used);
        ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
        ui.data_mut(|d| d.insert_temp(width_id.with("want"), 0.0_f32));
        let inner = contents(ui);
        let want = ui.data(|d| d.get_temp::<f32>(width_id.with("want"))).unwrap_or(0.0).clamp(lo, MENU_MAX.max(lo));
        if (want - used).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(width_id, want));
            ui.ctx().request_discard("menu width");
        }
        inner
    })
}

fn want_width(ui: &Ui, w: f32) {
    if let Some(id) = with(ui.ctx(), |s| s.drawing.last().copied()) {
        let key = id.with("width").with("want");
        ui.data_mut(|d| {
            let v = d.get_temp_mut_or_default::<f32>(key);
            *v = v.max(w);
        });
    }
}

fn item_font() -> FontId {
    FontId::proportional(13.0)
}

/// `c` as drawn by a widget that is enabled or not.
fn fade(enabled: bool, c: Color32) -> Color32 {
    if enabled {
        c
    } else {
        c.gamma_multiply(0.4)
    }
}

/// A menu or list row: check column, label, right-aligned hint (shortcut, detail) or submenu arrow.
pub struct Item<'a> {
    label: &'a str,
    hint: &'a str,
    check: Option<bool>,
    selected: bool,
    enabled: bool,
    danger: bool,
    submenu: bool,
    color: Option<Color32>,
    icon: Option<&'a str>,
}

pub fn item(label: &str) -> Item<'_> {
    Item { label, hint: "", check: None, selected: false, enabled: true, danger: false, submenu: false, color: None, icon: None }
}

impl<'a> Item<'a> {
    /// Reserves the check column and shows a check when `on`.
    pub fn check(mut self, on: bool) -> Self {
        self.check = Some(on);
        self
    }
    /// Selected row of a list: accent tint and check.
    pub fn selected(mut self, on: bool) -> Self {
        self.selected = on;
        self.check(on)
    }
    pub fn shortcut(mut self, text: &'a str) -> Self {
        self.hint = text;
        self
    }
    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
    /// Label colour other than the text colour (the tab menu's string colours).
    pub fn color(mut self, c: Color32) -> Self {
        self.color = Some(c);
        self
    }
    /// Small icon at the right end of the row.
    pub fn icon(mut self, name: Option<&'a str>) -> Self {
        self.icon = name;
        self
    }
    pub fn submenu(mut self) -> Self {
        self.submenu = true;
        self
    }

    /// True when picked: click, Enter, or Right on a submenu row.
    pub fn show(self, ui: &mut Ui) -> bool {
        self.show_response(ui).1
    }

    pub fn show_response(self, ui: &mut Ui) -> (Response, bool) {
        let ctx = ui.ctx().clone();
        let font = item_font();
        let pad = 8.0;
        let check_w = if self.check.is_some() { 14.0 + 8.0 } else { 0.0 };
        let label = ui.painter().layout_no_wrap(self.label.to_owned(), font, Color32::PLACEHOLDER);
        let hint = (!self.hint.is_empty()).then(|| ui.painter().layout_no_wrap(self.hint.to_owned(), FontId::proportional(12.0), Color32::PLACEHOLDER));
        let tail = hint.as_ref().map_or(0.0, |g| g.size().x + 16.0) + if self.submenu { 16.0 + 8.0 } else { 0.0 } + if self.icon.is_some() { 14.0 + 16.0 } else { 0.0 };
        want_width(ui, pad + check_w + label.size().x + tail + pad + 2.0 * f32::from(theme::POPUP_PAD));
        let sense = if self.enabled { Sense::click() } else { Sense::hover() };
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), px(&ctx, theme::ITEM_H)), sense);
        if self.enabled {
            with(&ctx, |s| {
                if s.drawing.last() == s.open.last().map(|e| &e.id) {
                    s.items.push(r.id);
                }
            });
        }
        let radius = CornerRadius::same(theme::ITEM_RADIUS);
        let p = ui.painter();
        let fill = if self.selected {
            theme::item_selected()
        } else if self.enabled && r.hovered() {
            theme::ITEM_HOVER
        } else {
            Color32::TRANSPARENT
        };
        p.rect_filled(rect, radius, fill);
        if r.has_focus() {
            p.rect_stroke(rect, radius, theme::focus_ring(), StrokeKind::Inside);
        }
        let fade = |c| fade(self.enabled, c);
        let text = fade(if self.danger { theme::ERROR } else { self.color.unwrap_or(theme::TEXT) });
        let y = rect.center().y;
        let mut x = rect.left() + pad;
        if self.check == Some(true) {
            kit::icon_tinted(ui, "check", Rect::from_center_size(pos2(x + 7.0, y), vec2(14.0, 14.0)), 14.0, fade(theme::accent()));
        }
        x += check_w;
        p.galley(pos2(x, y - label.size().y / 2.0), label, text);
        let mut right = rect.right() - pad;
        if self.submenu {
            kit::icon_tinted(ui, "chevron-right", Rect::from_center_size(pos2(right - 8.0, y), vec2(16.0, 16.0)), 16.0, fade(theme::HINT));
            right -= 24.0;
        }
        if let Some(name) = self.icon {
            kit::icon_tinted(ui, name, Rect::from_center_size(pos2(right - 7.0, y), vec2(14.0, 14.0)), 14.0, fade(theme::HINT));
            right -= 22.0;
        }
        if let Some(g) = hint {
            p.galley(pos2(right - g.size().x, y - g.size().y / 2.0), g, fade(theme::HINT));
        }
        let right_key = self.submenu && r.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowRight));
        let picked = self.enabled && (r.clicked() || right_key);
        (r, picked)
    }
}

pub fn separator(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
    ui.painter().hline(rect.x_range().shrink(2.0), rect.center().y, theme::line(ui.ctx(), theme::SEPARATOR));
}

/// The line between the parts of a dialog.
pub fn dialog_rule(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, theme::line(ui.ctx(), theme::DIALOG_BORDER));
}

pub fn section_label(ui: &mut Ui, text: &str) {
    let g = ui.painter().layout_no_wrap(text.to_owned(), FontId::proportional(11.0), theme::HINT);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y + 8.0), Sense::hover());
    ui.painter().galley(pos2(rect.left() + 8.0, rect.bottom() - 2.0 - g.size().y), g, theme::HINT);
}

/// A spinner and `text` on one item-high row: an analysis running for the popup it is in.
pub fn busy_row(ui: &mut Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), px(ui.ctx(), theme::ITEM_H)), Sense::hover());
    let spin = Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), vec2(14.0, 14.0));
    egui::Spinner::new().size(14.0).color(theme::accent()).paint_at(ui, spin);
    let g = ui.painter().layout_no_wrap(text.to_owned(), item_font(), theme::HINT);
    want_width(ui, 32.0 + g.size().x + 12.0);
    ui.painter().galley(pos2(spin.right() + 10.0, rect.center().y - g.size().y / 2.0), g, theme::HINT);
}

/// Wrapped hint text inside a popup, inset like the item labels.
pub fn popup_hint(ui: &mut Ui, text: &str) {
    egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| {
        ui.label(egui::RichText::new(text).size(11.0).color(theme::HINT));
    });
}

/// The rows of a dropdown list (selected one tinted and checked). Returns the clicked index.
pub fn list_rows(ui: &mut Ui, items: &[String], selected: Option<usize>) -> Option<usize> {
    let mut picked = None;
    for (i, text) in items.iter().enumerate() {
        if item(text).selected(selected == Some(i)).show(ui) {
            picked = Some(i);
        }
    }
    picked
}

/// A popover: title, close button, then `body`; `width` is its inner width.
pub fn popover<R>(ui: &Ui, id: Id, anchor: &Response, right: bool, title: &str, width: f32, body: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let [h, v] = theme::POPOVER_PAD;
    let frame = theme::popup_frame(ui.ctx()).inner_margin(egui::Margin::symmetric(h, v));
    let mut close_clicked = false;
    let inner = show_at(ui.ctx(), anchor.layer_id, id, anchor.rect, right, frame, |ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(title).size(13.0).family(theme::medium()).color(theme::LABEL));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close_clicked = kit::ibtn_sized(ui, "close", "Close (Esc)", false, 24.0, 16.0).clicked();
            });
        });
        body(ui)
    });
    if close_clicked {
        close(ui.ctx(), id);
    }
    inner
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ButtonKind {
    Secondary,
    Primary,
    Destructive,
}

/// A button face: icon (16 px, before the label) and label, sized to the label, never wrapped. Returns the
/// allocated rect, the response and the paint step (rect fill and edge, then icon and label in `text`).
fn face(ui: &mut Ui, label: &str, icon: Option<&str>) -> (Rect, Response, impl FnOnce(&Ui, Rect, Color32)) {
    let ctx = ui.ctx().clone();
    let galley = ui.painter().layout_no_wrap(label.to_owned(), kit::medium13(), Color32::PLACEHOLDER);
    // Optical padding: the icon's glyph leaves ~2 px empty in its 16 px box.
    let (left, icon_w) = if icon.is_some() { (12.0, 16.0 + 4.0) } else { (14.0, 0.0) };
    let size = vec2(px(&ctx, left + icon_w + galley.size().x + 14.0), px(&ctx, galley.size().y.max(16.0) + 16.0));
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    let icon = icon.map(str::to_owned);
    let paint = move |ui: &Ui, rect: Rect, text: Color32| {
        let mut x = rect.left() + left;
        if let Some(name) = icon {
            kit::icon_tinted(ui, &name, Rect::from_min_size(pos2(x, rect.center().y - 8.0), vec2(16.0, 16.0)), 16.0, text);
            x += icon_w;
        }
        ui.painter().galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, text);
    };
    (rect, r, paint)
}

/// A dialog or form button: see [`face`].
pub fn button(ui: &mut Ui, label: &str, icon: Option<&str>, kind: ButtonKind) -> Response {
    let ctx = ui.ctx().clone();
    let (rect, r, paint) = face(ui, label, icon);
    let on = ui.is_enabled();
    let hovered = on && r.hovered();
    let (fill, edge, text) = match kind {
        ButtonKind::Primary => (if hovered { theme::accent_hover() } else { theme::accent() }, Color32::TRANSPARENT, theme::accent_text_on()),
        ButtonKind::Destructive => (if hovered { theme::ERROR.gamma_multiply(0.85) } else { theme::ERROR }, Color32::TRANSPARENT, theme::ERROR_TEXT_ON),
        ButtonKind::Secondary => (if hovered { theme::ITEM_HOVER } else { Color32::TRANSPARENT }, theme::SEPARATOR, theme::TEXT),
    };
    let fade = |c| fade(on, c);
    let radius = CornerRadius::same(theme::CONTROL_RADIUS);
    ui.painter().rect(rect, radius, fade(fill), Stroke::new(px(&ctx, 1.0), fade(edge)), StrokeKind::Inside);
    if r.has_focus() {
        ui.painter().rect_stroke(rect.expand(1.0), radius, theme::focus_ring(), StrokeKind::Outside);
    }
    paint(ui, rect, fade(text));
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, label));
    r
}

/// One button of a dialog row.
#[derive(Clone, Copy)]
pub struct Btn<'a> {
    pub label: &'a str,
    pub icon: &'a str,
    pub kind: ButtonKind,
}

impl<'a> Btn<'a> {
    pub const fn new(label: &'a str, icon: &'a str, kind: ButtonKind) -> Self {
        Self { label, icon, kind }
    }
    pub const fn cancel() -> Self {
        Self::new("Cancel", "close", ButtonKind::Secondary)
    }
}

/// A right-aligned row of buttons in the given order (secondary first, primary last) that wraps when the dialog
/// is too narrow. `ring` draws the focus ring on that button while nothing else has the focus. Returns the click.
pub fn button_row(ui: &mut Ui, buttons: &[Btn], ring: Option<usize>, enabled: &[bool]) -> Option<usize> {
    let mut picked = None;
    ui.with_layout(Layout::right_to_left(Align::Center).with_main_wrap(true), |ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        for (i, b) in buttons.iter().enumerate().rev() {
            let r = ui.add_enabled_ui(enabled.get(i).copied().unwrap_or(true), |ui| button(ui, b.label, Some(b.icon), b.kind)).inner;
            if ring == Some(i) && ui.ctx().memory(|m| m.focused().is_none()) {
                ui.painter().rect_stroke(r.rect.expand(1.0), CornerRadius::same(theme::CONTROL_RADIUS), theme::focus_ring(), StrokeKind::Outside);
            }
            if r.clicked() {
                picked = Some(i);
            }
        }
    });
    picked
}

fn modal_shown_id() -> Id {
    Id::unique("kit_modal_shown")
}

/// Whether a blocking [`Modal`] was shown in this pass or the last one (for shortcuts read before it draws).
pub fn modal_shown(ctx: &Context) -> bool {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<u64>(modal_shown_id())).is_some_and(|p| p + 1 >= pass)
}

fn modal_rect_id() -> Id {
    Id::unique("kit_modal_rect")
}

/// Where modals of the current tab put their scrim (the tab's content, below the title bar); default the window.
pub fn set_modal_rect(ctx: &Context, rect: Rect) {
    ctx.data_mut(|d| d.insert_temp(modal_rect_id(), rect));
}

/// How high the toasts may stack: the bottom of whatever tops the current tab (its toolbar, else the title bar).
pub fn set_toast_top(ctx: &Context, y: f32) {
    ctx.data_mut(|d| d.insert_temp(Id::unique("kit_toast_top"), y));
}

fn modal_rect(ctx: &Context) -> Rect {
    ctx.data(|d| d.get_temp(modal_rect_id())).unwrap_or_else(|| ctx.content_rect())
}

/// A modal dialog: scrim over [`modal_rect`], centred panel, title, body, button row. Enter is the default button
/// (the first primary; Cancel when there is a destructive one), Escape is Cancel (the button with the `close` icon).
pub struct Modal<'a> {
    title: String,
    buttons: &'a [Btn<'a>],
    enabled: &'a [bool],
    width: f32,
    blocking: bool,
    anchor: Option<Rect>,
}

impl<'a> Modal<'a> {
    pub fn new(title: impl Into<String>, buttons: &'a [Btn<'a>]) -> Self {
        Self { title: title.into(), buttons, enabled: &[], width: 340.0, blocking: true, anchor: None }
    }
    /// Without the scrim: the view behind stays usable (same panel, keys and buttons).
    pub fn blocking(mut self, on: bool) -> Self {
        self.blocking = on;
        self
    }
    /// Beside `rect` (below it, else above) instead of centred.
    pub fn anchor(mut self, rect: Rect) -> Self {
        self.anchor = Some(rect);
        self
    }
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }
    /// Per-button enabled flags (missing ones are enabled).
    pub fn enabled(mut self, enabled: &'a [bool]) -> Self {
        self.enabled = enabled;
        self
    }

    fn cancel(&self) -> Option<usize> {
        self.buttons.iter().position(|b| b.icon == "close")
    }

    fn default_button(&self) -> Option<usize> {
        if self.buttons.iter().any(|b| b.kind == ButtonKind::Destructive) {
            self.cancel()
        } else {
            self.buttons.iter().position(|b| b.kind == ButtonKind::Primary)
        }
    }

    pub fn show<R>(self, ctx: &Context, id: impl std::hash::Hash + std::fmt::Debug, body: impl FnOnce(&mut Ui) -> R) -> (Option<usize>, R) {
        let pass = ctx.cumulative_pass_nr();
        if self.blocking {
            ctx.data_mut(|d| d.insert_temp(modal_shown_id(), pass));
        }
        let id = kit::uid(("kit_modal", id));
        let area = modal_rect(ctx);
        // Keys are read from the second frame on: the key that opened the dialog does not answer it.
        let last = ctx.data(|d| d.get_temp::<u64>(id.with("pass")));
        ctx.data_mut(|d| d.insert_temp(id.with("pass"), pass));
        let fresh = last.is_none_or(|l| l + 1 < pass);
        // The body never shrinks while the dialog stays open, so the buttons keep their place.
        let body_h = id.with("body_h");
        let min_h = if fresh { 0.0 } else { ctx.data(|d| d.get_temp::<f32>(body_h)).unwrap_or(0.0) };
        let scrim = self.blocking.then(|| {
            egui::Area::new(id.with("scrim")).order(Order::Foreground).fixed_pos(area.min).constrain(false).fade_in(false).show(ctx, |ui| {
                let (rect, r) = ui.allocate_exact_size(area.size(), Sense::click_and_drag());
                ui.painter().rect_filled(rect, 0.0, theme::SCRIM);
                r
            })
        });
        let (default, cancel) = (self.default_button(), self.cancel());
        let (pivot, pos) = match self.anchor {
            None => (Align2::CENTER_CENTER, area.center()),
            Some(a) => {
                const GAP: f32 = 8.0;
                let h = ctx.memory(|m| m.area_rect(id)).map_or(0.0, |r| r.height());
                if a.bottom() + GAP + h <= area.bottom() || a.top() - GAP - h < area.top() {
                    (Align2::CENTER_TOP, pos2(a.center().x, a.bottom() + GAP))
                } else {
                    (Align2::CENTER_BOTTOM, pos2(a.center().x, a.top() - GAP))
                }
            }
        };
        let shown = egui::Area::new(id).order(Order::Foreground).pivot(pivot).fixed_pos(pos).constrain_to(area).fade_in(false).show(ctx, |ui| {
            theme::dialog_frame(ctx)
                .show(ui, |ui| {
                    ui.set_width(self.width);
                    ui.spacing_mut().item_spacing.y = 12.0;
                    ui.label(egui::RichText::new(&self.title).size(16.0).family(theme::medium()).color(theme::TEXT));
                    let body = ui.scope_builder(UiBuilder::new(), body);
                    let content_h = body.response.rect.height();
                    ui.add_space((min_h - content_h).max(0.0));
                    ui.data_mut(|d| d.insert_temp(body_h, content_h.max(min_h)));
                    let inner = body.inner;
                    if self.buttons.is_empty() {
                        return (None, inner);
                    }
                    dialog_rule(ui);
                    let picked = button_row(ui, self.buttons, default, self.enabled);
                    (picked, inner)
                })
                .inner
        });
        if let Some(scrim) = scrim {
            ctx.move_to_top(scrim.response.layer_id);
        }
        ctx.move_to_top(shown.response.layer_id);
        // Popups opened from the dialog stay above it.
        for layer in with(ctx, |s| s.open.iter().filter_map(|e| e.layer).collect::<Vec<_>>()) {
            ctx.move_to_top(layer);
        }
        let (mut picked, inner) = shown.inner;
        let free = !kit::typing(ctx) && !any_open(ctx);
        let usable = |i: Option<usize>| i.filter(|i| self.enabled.get(*i).copied().unwrap_or(true));
        if picked.is_none() && free && !fresh {
            let focused = ctx.memory(|m| m.focused().is_some());
            if !focused && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                picked = usable(default);
            } else if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                picked = usable(cancel);
            }
        }
        (picked, inner)
    }
}

/// A 16 px check box and its label; returns whether it was toggled.
pub fn checkbox(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let ctx = ui.ctx().clone();
    let galley = ui.painter().layout_no_wrap(label.to_owned(), item_font(), Color32::PLACEHOLDER);
    let size = vec2(16.0 + 8.0 + galley.size().x, px(&ctx, 24.0));
    let (rect, mut r) = ui.allocate_exact_size(size, Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    let enabled = ui.is_enabled();
    let fade = |c| fade(enabled, c);
    let boxr = Rect::from_min_size(pos2(rect.left(), rect.center().y - 8.0), vec2(16.0, 16.0));
    let radius = CornerRadius::same(4);
    if *on {
        ui.painter().rect_filled(boxr, radius, fade(theme::accent()));
        kit::icon_tinted(ui, "check", boxr, 14.0, fade(theme::accent_text_on()));
    } else {
        let edge = if enabled && r.hovered() { theme::BORDER_STRONG } else { theme::SEPARATOR };
        ui.painter().rect(boxr, radius, theme::INPUT_BG, Stroke::new(px(&ctx, 1.0), fade(edge)), StrokeKind::Inside);
    }
    if r.has_focus() {
        ui.painter().rect_stroke(boxr.expand(1.0), radius, theme::focus_ring(), StrokeKind::Outside);
    }
    ui.painter().galley(pos2(boxr.right() + 8.0, rect.center().y - galley.size().y / 2.0), galley, fade(theme::TEXT));
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, *on, label));
    r
}

/// One choice of a [`segmented`] control: value, label, optional icon, tooltip.
pub type Segment<'a, T> = (T, &'a str, Option<&'a str>, &'a str);

/// Joined buttons, the current one filled with the accent. Returns whether the value changed.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, choices: &[Segment<T>]) -> bool {
    let ctx = ui.ctx().clone();
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let last = choices.len().saturating_sub(1);
        for (i, (v, label, icon, tip)) in choices.iter().enumerate() {
            let on = *value == *v;
            let (rect, r, paint) = face(ui, label, *icon);
            let r8 = theme::CONTROL_RADIUS;
            let radius = CornerRadius { nw: if i == 0 { r8 } else { 0 }, sw: if i == 0 { r8 } else { 0 }, ne: if i == last { r8 } else { 0 }, se: if i == last { r8 } else { 0 } };
            let (fill, text) = if on {
                (theme::accent(), theme::accent_text_on())
            } else if r.hovered() {
                (theme::ITEM_HOVER, theme::TEXT)
            } else {
                (Color32::TRANSPARENT, theme::TEXT)
            };
            ui.painter().rect(rect, radius, fill, Stroke::new(px(&ctx, 1.0), if on { Color32::TRANSPARENT } else { theme::SEPARATOR }), StrokeKind::Inside);
            if r.has_focus() {
                ui.painter().rect_stroke(rect.expand(1.0), radius, theme::focus_ring(), StrokeKind::Outside);
            }
            paint(ui, rect, text);
            if r.tip(*tip).clicked() && !on {
                *value = *v;
                changed = true;
            }
        }
    });
    changed
}

/// A plain text field `width` wide in the kit style (no commit normalisation).
pub fn input(ui: &mut Ui, text: &mut String, width: f32) -> Response {
    let height = px(ui.ctx(), 32.0);
    kit::text_field(ui, kit::FieldOpts { width, height, invalid: false, left: 10, right: 10, commit: &|_| None, tip: "", placeholder: "" }, |_| {}, text, |_| {})
}

/// Tooltips in the tooltip frame, with an optional second part (a shortcut) in the hint colour.
pub trait Tip: Sized {
    fn tip(self, text: impl Into<String>) -> Self {
        self.tip_keys(text, "")
    }
    fn tip_keys(self, text: impl Into<String>, keys: &str) -> Self;
}

impl Tip for Response {
    fn tip_keys(self, text: impl Into<String>, keys: &str) -> Self {
        let text = text.into();
        if text.is_empty() {
            return self;
        }
        let (text, keys) = if keys.is_empty() { split_keys(&text) } else { (text.as_str(), keys) };
        // Disabled controls explain themselves too.
        let mut tooltip = if self.enabled() { egui::Tooltip::for_enabled(&self) } else { egui::Tooltip::for_disabled(&self) };
        tooltip.popup = tooltip.popup.frame(theme::tooltip_frame(&self.ctx));
        tooltip.show(|ui| tip_body(ui, text, keys));
        self
    }
}

/// "Name (Ctrl+N)" -> ("Name", "Ctrl+N"): the keymap's tooltip form. Parentheses with words stay in the text.
pub fn split_keys(text: &str) -> (&str, &str) {
    let Some((at, keys)) = text.strip_suffix(')').and_then(|t| t.rfind(" (").map(|i| (i, &t[i + 2..]))) else { return (text, "") };
    let shortcut = !keys.is_empty() && !keys.contains(' ') && (keys.contains('+') || (keys.len() <= 6 && keys.starts_with(|c: char| c.is_ascii_uppercase() || c.is_ascii_digit())));
    if shortcut {
        (&text[..at], keys)
    } else {
        (text, "")
    }
}

fn tip_body(ui: &mut Ui, text: &str, keys: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(egui::RichText::new(text).size(12.0).color(theme::LABEL));
        if !keys.is_empty() {
            ui.label(egui::RichText::new(keys).size(12.0).family(theme::medium()).color(theme::HINT));
        }
    });
}

/// A tooltip at `pos` (for drags: not tied to a widget).
pub fn tooltip_at(ctx: &Context, id: Id, pos: egui::Pos2, text: &str) {
    egui::Area::new(id).order(Order::Tooltip).fixed_pos(pos).interactable(false).show(ctx, |ui| {
        theme::tooltip_frame(ctx).show(ui, |ui| tip_body(ui, text, ""));
    });
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

impl ToastKind {
    fn bar(self) -> Color32 {
        match self {
            Self::Info => theme::HINT,
            Self::Success => theme::SUCCESS,
            Self::Warning => theme::accent(),
            Self::Error => theme::ERROR,
        }
    }
}

pub struct ToastView<'a> {
    pub text: &'a str,
    pub kind: ToastKind,
    pub action: Option<&'a str>,
}

const TOAST_W: f32 = 300.0;

/// The toast stack, right-aligned above `bottom` (a button from [`toast_button`]) and scrolling once it would pass
/// [`set_toast_top`]; a fixed width (texts wrap). Returns its rect and the index of a toast whose action was clicked.
pub fn toasts(ctx: &Context, items: &[ToastView], bottom: f32) -> (Rect, Option<usize>) {
    let mut clicked = None;
    let screen = ctx.content_rect();
    let top = ctx.data(|d| d.get_temp(Id::unique("kit_toast_top"))).unwrap_or(screen.top());
    let height = (bottom - top - 8.0).max(0.0);
    let area = egui::Area::new(Id::unique("kit_toasts")).anchor(Align2::RIGHT_BOTTOM, [-crate::toolbar_layout::MARGIN, bottom - screen.bottom()]).order(Order::Tooltip);
    let mut stack = |ui: &mut Ui| {
        // Room for the frames' shadows on the sides.
        ui.set_clip_rect(ui.clip_rect().expand2(vec2(16.0, 0.0)));
        ui.spacing_mut().item_spacing.y = 8.0;
        for (i, t) in items.iter().enumerate() {
            let frame = theme::popup_frame(ctx).inner_margin(egui::Margin { left: 15, right: 12, top: 10, bottom: 10 });
            let r = frame.show(ui, |ui| {
                ui.set_width(TOAST_W - 27.0);
                ui.horizontal_top(|ui| {
                    let action_w = t.action.map_or(0.0, |a| ui.painter().layout_no_wrap(a.to_owned(), kit::medium13(), theme::TEXT).size().x + 10.0);
                    let w = ui.available_width() - action_w;
                    // A first line followed by more is the title; the rest is the detail.
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        let text = |s: &str, color| egui::Label::new(egui::RichText::new(s).size(13.0).color(color)).wrap();
                        match t.text.split_once('\n') {
                            Some((title, detail)) => {
                                ui.add(egui::Label::new(egui::RichText::new(title).size(13.0).family(theme::medium()).color(theme::TEXT)));
                                ui.add(text(detail, theme::HINT));
                            }
                            None => {
                                ui.add(text(t.text, theme::TEXT));
                            }
                        }
                    });
                    if let Some(a) = t.action {
                        let l = ui.add(egui::Label::new(egui::RichText::new(a).size(13.0).family(theme::medium()).color(theme::accent())).sense(Sense::click()));
                        if l.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            clicked = Some(i);
                        }
                    }
                });
            });
            let rect = r.response.rect;
            // The left edge of the rounded frame, so the bar follows its corners.
            let bar = Rect::from_min_max(rect.min, pos2(rect.left() + 3.0, rect.bottom()));
            ui.painter().with_clip_rect(bar).rect_filled(rect, theme::POPUP_RADIUS, t.kind.bar());
        }
    };
    // `min_scrolled_height`: else the area's size of the last frame would cap the height.
    let shown = area.show(ctx, |ui| egui::ScrollArea::vertical().max_height(height).min_scrolled_height(height).stick_to_bottom(true).show(ui, &mut stack));
    keep_wheel(&shown.response);
    (shown.response.rect, clicked)
}

/// The toggle of the message history, a one-button toolbar in the bottom right corner of the window. Returns its rect.
pub fn toast_button(ctx: &Context, open: &mut bool) -> Rect {
    let area = egui::Area::new(Id::unique("kit_toast_button")).anchor(Align2::RIGHT_BOTTOM, [-crate::toolbar_layout::MARGIN, -8.0]).order(Order::Tooltip);
    let shown = area.show(ctx, |ui| {
        kit::group_panel().shadow(theme::POPUP_SHADOW).show(ui, |ui| {
            if kit::ibtn(ui, "messages", "Messages", *open).clicked() {
                *open = !*open;
            }
        });
    });
    shown.response.rect
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/ui/popups.rs"]
mod tests;
