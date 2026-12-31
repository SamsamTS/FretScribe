//! Toolbar widgets: icon buttons, captioned groups, dropdown selectors.

use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontFamily, FontId, Frame, Id, Image, ImageSource, Key, Layout, Margin, Painter, Pos2, Rect, Response, Role, Sense, Shape, Stroke, StrokeKind,
    TextEdit, Ui, Vec2, WidgetInfo,
};

use crate::theme;

pub use crate::popups::*;

macro_rules! icons {
    ($($n:literal),* $(,)?) => {
        /// The bundled SVG icon called `name` (panics on an unknown name: they are all literals).
        pub fn icon(name: &str) -> ImageSource<'static> {
            match name {
                $($n => egui::include_image!(concat!("../assets/icons/", $n, ".svg")),)*
                _ => panic!("unknown icon {name}"),
            }
        }
    };
}

icons!(
    "copy",
    "cut",
    "paste",
    "dead-note",
    "harmonic",
    "palm-mute",
    "vibrato",
    "ghost-note",
    "bend",
    "prebend",
    "link-slide",
    "link-slide-shift",
    "slap",
    "auto-vibrato",
    "let-ring",
    "add-track",
    "grid",
    "import",
    "save",
    "save-as",
    "export",
    "undo",
    "redo",
    "skip-start",
    "play",
    "pause",
    "stop",
    "play-selection",
    "loop",
    "follow-playhead",
    "keep-pitch",
    "synth",
    "guitar-focus",
    "snap",
    "follow-grid",
    "stay-with-audio",
    "rhythm",
    "tuning",
    "capo",
    "tuning-fork",
    "detect",
    "edit-measures",
    "add-barline",
    "auto-tempo",
    "re-infer-tab",
    "zoom-in",
    "zoom-out",
    "zoom-fit",
    "chevron-down",
    "minus",
    "plus",
    "mute",
    "solo",
    "star",
    "star-filled",
    "auto-sync",
    "reset-offset",
    "chevron-right",
    "chevron-up",
    "string-colors",
    "apply-following",
    "apply-previous",
    "stem",
    "messages",
    "apply-all",
    "layers",
    "onsets",
    "settings",
    "link",
    "unlink",
    "link-type",
    "grace",
    "to-grace",
    "grace-swap",
    "brush-stroke",
    "trash",
    "legato",
    "lock",
    "guitar-8vb",
    "role-guitar",
    "role-bass",
    "role-drums",
    "role-other",
    "grip",
    "more",
    "close",
    "check",
    "collapse-group",
    "expand-group",
    "export-musicxml",
    "export-gp",
    "repeat-start",
    "repeat-end",
    "alt-ending",
);

pub const BUTTON: f32 = 36.0;
const GROUP_RADIUS: u8 = 12;

/// Whether a text field has the keyboard. (`Context::wants_keyboard_input` is true for any focused widget, such
/// as a button that was just clicked or a menu that closed, which must not block the shortcuts.)
pub fn typing(ctx: &egui::Context) -> bool {
    ctx.memory(|m| m.focused()).is_some_and(|id| TextEdit::load_state(ctx, id).is_some())
}

thread_local! {
    static SCOPE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Ids made by [`uid`] belong to this scope until it changes: the app sets one per tab, so that two tabs showing
/// the same track keep separate widget state. 0 is the window's.
pub fn set_scope(scope: u64) {
    SCOPE.set(scope);
}

/// `Id::unique` within the current scope.
pub fn uid(source: impl std::hash::Hash + std::fmt::Debug) -> Id {
    Id::unique((SCOPE.get(), source))
}

/// Installs the SVG image loaders; call once at start.
pub fn install(ctx: &egui::Context) {
    egui_extras::install_image_loaders(ctx);
    ctx.on_begin_pass("popup_stack", std::sync::Arc::new(|ui: &mut Ui| crate::popups::begin_pass(ui.ctx())));
    ctx.on_begin_pass(
        "drag_cancel",
        std::sync::Arc::new(|ui: &mut Ui| {
            let ctx = ui.ctx();
            if !ctx.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
                ctx.data_mut(|d| d.remove::<bool>(Id::unique(DRAG_CANCELLED)));
            }
        }),
    );
    ctx.on_begin_pass("click_buttons", std::sync::Arc::new(|ui: &mut Ui| track_clicks(ui.ctx())));
}

/// (the click before the last one, the last one) were made with the primary button.
const CLICK_BUTTONS: &str = "click_buttons";

fn track_clicks(ctx: &egui::Context) {
    let clicks: Vec<bool> = ctx.input(|i| {
        let release = |e: &egui::Event| match e {
            egui::Event::PointerButton { button, pressed: false, .. } => Some(*button == egui::PointerButton::Primary),
            _ => None,
        };
        i.events.iter().filter_map(release).collect()
    });
    let id = Id::unique(CLICK_BUTTONS);
    for primary in clicks {
        ctx.data_mut(|d| {
            let last = d.get_temp::<(bool, bool)>(id).is_none_or(|c| c.1);
            d.insert_temp(id, (last, primary));
        });
    }
}

/// A double click of the primary button. egui counts clicks whatever the button, so that a right click then a
/// left one reads as double: use this (or [`double_clicked`]) instead of egui's own.
pub fn primary_double(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary)) && ctx.data(|d| d.get_temp::<(bool, bool)>(Id::unique(CLICK_BUTTONS))).is_none_or(|c| c.0)
}

/// [`primary_double`] on a widget.
pub fn double_clicked(r: &egui::Response) -> bool {
    r.double_clicked() && primary_double(&r.ctx)
}

const DRAG_CANCELLED: &str = "drag_cancelled";

/// Whether the running drag made with `button` is called off: Esc, or a press of the other button. egui
/// reports the end of such a drag as an ordinary drop, so ask this (only while dragging) before applying one.
pub fn drag_cancelled(ctx: &egui::Context, button: egui::PointerButton) -> bool {
    use egui::PointerButton::{Primary, Secondary};
    let other = if button == Primary { Secondary } else { Primary };
    let cancelled = ctx.input_mut(|i| {
        let escape = i.key_pressed(egui::Key::Escape);
        if escape {
            i.consume_key(i.modifiers, egui::Key::Escape);
        }
        escape || i.pointer.button_pressed(other)
    });
    if cancelled {
        ctx.stop_dragging();
        ctx.data_mut(|d| d.insert_temp(Id::unique(DRAG_CANCELLED), true));
    }
    cancelled
}

/// True until every button is up after a cancelled drag: their releases must not act as clicks.
pub fn clicks_swallowed(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(Id::unique(DRAG_CANCELLED))).unwrap_or(false)
}

/// Where `response` was left-clicked, unless that click only ended a cancelled drag.
pub fn click_pos(response: &egui::Response) -> Option<egui::Pos2> {
    response.interact_pointer_pos().filter(|_| response.clicked() && !clicks_swallowed(&response.ctx))
}

/// The medium 13 px font of fields and header controls.
pub fn medium13() -> FontId {
    FontId::new(13.0, theme::medium())
}

fn text_width(ui: &Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.to_owned(), medium13(), theme::TEXT).size().x
}

/// Paints the icon `name` centred in `rect` at `size` px, multiplied by `tint` (faded when the `Ui` is disabled).
pub fn icon_tinted(ui: &Ui, name: &str, rect: Rect, size: f32, tint: Color32) {
    let tint = if ui.is_enabled() { tint } else { tint.gamma_multiply(0.4) };
    Image::new(icon(name)).tint(tint).paint_at(ui, Rect::from_center_size(rect.center(), vec2(size, size)));
}

fn labelled(r: Response, tip: &str) -> Response {
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, tip));
    r.tip(tip)
}

/// Paints a button's background in the toolbar style: `on` is the toggled look, `fill` a solid colour.
pub fn button_bg(ui: &Ui, rect: Rect, hovered: bool, focused: bool, on: bool, fill: Option<Color32>, radius: u8) {
    let hovered = hovered && ui.is_enabled();
    let (bg, edge) = match (on, fill) {
        (true, _) => (theme::accent().gamma_multiply(0.16), theme::accent()),
        (_, Some(f)) => (if hovered { theme::accent_hover() } else { f }, Color32::TRANSPARENT),
        _ => (if hovered { theme::BORDER } else { Color32::TRANSPARENT }, Color32::TRANSPARENT),
    };
    ui.painter().rect(rect, CornerRadius::same(radius), bg, Stroke::new(1.0_f32, edge), StrokeKind::Inside);
    if focused {
        ui.painter().rect_stroke(rect.expand(1.0), CornerRadius::same(radius), theme::focus_ring(), StrokeKind::Outside);
    }
}

fn frame(ui: &mut Ui, size: egui::Vec2, on: bool, fill: Option<Color32>, radius: u8) -> (Response, Rect) {
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    button_bg(ui, rect, r.hovered(), r.has_focus(), on, fill, radius);
    (r, rect)
}

/// Paints the icon `name` centred in `rect` at `size` px, white (the icons carry their own shades).
pub fn icon_at(ui: &Ui, name: &str, rect: Rect, size: f32) {
    icon_tinted(ui, name, rect, size, Color32::WHITE);
}

/// Radius of a slider handle.
const HANDLE: f32 = 6.0;

fn slider_x(rect: Rect, t: f32) -> f32 {
    egui::lerp(rect.left() + HANDLE..=rect.right() - HANDLE, t)
}

/// The position (0..=1) along the slider in `rect` under the x coordinate `x`.
pub fn slider_at(rect: Rect, x: f32) -> f32 {
    ((x - rect.left() - HANDLE) / (rect.width() - 2.0 * HANDLE)).clamp(0.0, 1.0)
}

/// Rail, accent fill and plain round handles (white when `hot`) of a slider across `rect`, at the
/// positions `at` (0..=1): one handle fills from the left, two fill between them.
pub fn paint_slider(ui: &Ui, rect: Rect, at: &[f32], hot: bool) {
    let p = ui.painter();
    let y = rect.center().y;
    let bar = |a: f32, b: f32, color| p.rect_filled(Rect::from_min_max(pos2(a, y - 2.0), pos2(b, y + 2.0)), 2.0, color);
    bar(slider_x(rect, 0.0), slider_x(rect, 1.0), theme::BORDER_STRONG);
    let from = if at.len() > 1 { at[0] } else { 0.0 };
    bar(slider_x(rect, from), slider_x(rect, at[at.len() - 1]), theme::accent());
    for &t in at {
        p.circle_filled(pos2(slider_x(rect, t), y), HANDLE, if hot { Color32::WHITE } else { theme::TEXT });
    }
}

/// How a numeric control moves: its range, the value a double-click restores, and the step of one
/// wheel notch (a ratio when `log`, which also spreads the range logarithmically).
#[derive(Clone)]
pub struct Scale {
    pub range: std::ops::RangeInclusive<f32>,
    pub default: f32,
    pub step: f32,
    pub log: bool,
}

/// A 150 px slider over `scale`: drag or click, wheel, double-click to reset. Marked changed when it moves `value`.
pub fn slider(ui: &mut Ui, value: &mut f32, scale: &Scale) -> Response {
    let (rect, mut r) = ui.allocate_exact_size(vec2(150.0, 20.0), Sense::click_and_drag());
    let (lo, hi) = (*scale.range.start(), *scale.range.end());
    let at = |t: f32| if scale.log { lo * (hi / lo).powf(t) } else { egui::lerp(lo..=hi, t) };
    let before = *value;
    if double_clicked(&r) {
        *value = scale.default;
    } else if let Some(p) = r.interact_pointer_pos() {
        // The roundest value within the pointer's precision, as egui's sliders pick it.
        let aim = ui.input(|i| i.aim_radius());
        let pick = |x: f32| f64::from(at(slider_at(rect, x)));
        *value = egui::emath::smart_aim::best_in_range_f64(pick(p.x - aim), pick(p.x + aim)) as f32;
    } else {
        wheel_value(ui, &r, value, &scale.range, scale.step, scale.log);
    }
    if *value != before {
        r.mark_changed();
    }
    let t = if scale.log { (*value / lo).ln() / (hi / lo).ln() } else { egui::emath::inverse_lerp(lo..=hi, *value).unwrap_or(0.0) };
    paint_slider(ui, rect, &[t.clamp(0.0, 1.0)], r.hovered() || r.dragged());
    r.widget_info(|| WidgetInfo::slider(ui.is_enabled(), f64::from(*value), ""));
    r
}

/// Restores `default` on a double-click of `r`; returns whether it did.
pub fn reset_on_double_click<T>(ui: &Ui, r: &Response, value: &mut T, default: T) -> bool {
    let reset = double_clicked(r);
    if reset {
        // A drag value would otherwise keep the text it was editing.
        ui.memory_mut(|m| m.surrender_focus(r.id));
        *value = default;
    }
    reset
}

pub fn caption_font() -> FontId {
    FontId::proportional(10.0)
}

/// A small uppercase caption (the style of group captions) at `pos`, centred on it.
pub fn caption_at(ui: &Ui, pos: Pos2, text: &str) {
    ui.painter().text(pos, Align2::CENTER_CENTER, text.to_uppercase(), caption_font(), theme::HINT);
}

/// A 36 px icon button; `on` marks a toggled state. Disabled when the `Ui` is.
pub fn ibtn(ui: &mut Ui, name: &str, tip: &str, on: bool) -> Response {
    ibtn_sized(ui, name, tip, on, BUTTON, 20.0)
}

pub fn ibtn_sized(ui: &mut Ui, name: &str, tip: &str, on: bool, side: f32, icon_px: f32) -> Response {
    let (r, rect) = frame(ui, vec2(side, side), on, None, 8);
    icon_tinted(ui, name, rect, icon_px, Color32::WHITE);
    labelled(r, tip)
}

/// The accent-filled play/pause button.
pub fn play_button(ui: &mut Ui, playing: bool) -> Response {
    filled_button(ui, if playing { "pause" } else { "play" }, "Play / pause (Space)", vec2(44.0, BUTTON), 20.0, 10)
}

/// An accent-filled icon button.
pub fn filled_button(ui: &mut Ui, name: &str, tip: &str, size: Vec2, icon_px: f32, radius: u8) -> Response {
    let (r, rect) = frame(ui, size, false, Some(theme::accent()), radius);
    icon_tinted(ui, name, rect, icon_px, theme::accent_text_on());
    labelled(r, tip)
}

const GROUP_PAD: f32 = 4.0;
/// A captioned group: the caption row, the gap under it and the panel (a row of buttons, its padding
/// and border). The toolbar and the overview share these, and the margin above and below them.
pub const TITLE_H: f32 = 16.0;
pub const TITLE_GAP: f32 = 4.0;
pub const PANEL_H: f32 = BUTTON + 2.0 * (GROUP_PAD + 1.0);
pub const GROUP_H: f32 = TITLE_H + TITLE_GAP + PANEL_H;
pub const GROUP_MARGIN: f32 = 8.0;

/// A rounded group of controls with a small uppercase caption above it.
pub fn group(ui: &mut Ui, caption: &str, add: impl FnOnce(&mut Ui)) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let caption_y = ui.cursor().top() + TITLE_H / 2.0;
        ui.add_space(TITLE_H + TITLE_GAP);
        let rect = group_frame(ui, add).rect;
        caption_at(ui, pos2(rect.center().x, caption_y), caption);
    });
}

/// The rounded panel of a group, without caption.
pub fn group_frame(ui: &mut Ui, add: impl FnOnce(&mut Ui)) -> Response {
    group_panel().show(ui, |ui| group_row(ui, add)).response
}

/// The frame of a group panel; its contents go through [`group_row`].
pub fn group_panel() -> Frame {
    Frame::new().fill(theme::PANEL_BG).stroke(Stroke::new(1.0_f32, theme::BORDER)).corner_radius(CornerRadius::same(GROUP_RADIUS)).inner_margin(GROUP_PAD)
}

/// A row of controls in a group panel: the gap between them equals the padding around them.
pub fn group_row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.set_min_height(BUTTON);
    ui.spacing_mut().item_spacing.x = GROUP_PAD;
    ui.spacing_mut().interact_size.y = BUTTON; // rows start tall, so earlier labels are centred too
    ui.horizontal(add);
}

/// A square panel filling `area` under a top border, holding groups of buttons (`groups` gives the
/// size of each; `add(ui, i)` draws button `i` counted across groups) with a separator between them.
/// Groups wrap onto rows of as many buttons as fit; the columns are centred.
pub fn tool_panel(ui: &mut Ui, area: Rect, groups: &[usize], mut add: impl FnMut(&mut Ui, usize)) {
    const PAD: f32 = 4.0;
    let fit = (((area.width() - PAD) / (BUTTON + PAD)) as usize).max(1);
    let columns = groups.iter().copied().max().unwrap_or(1).min(fit);
    let inner = columns as f32 * (BUTTON + PAD) - PAD;
    let border = Stroke::new(1.0_f32, theme::BORDER);
    ui.painter().rect_filled(area, 0.0, theme::PANEL_BG);
    ui.painter().hline(area.x_range(), area.top() + 0.5, border);
    let body = Rect::from_min_max(pos2(area.left() + ((area.width() - inner) / 2.0).floor(), area.top() + 1.0 + PAD), area.max);
    ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
        ui.spacing_mut().item_spacing = vec2(PAD, PAD);
        let mut first = 0;
        for (g, &count) in groups.iter().enumerate() {
            if g > 0 {
                let (r, _) = ui.allocate_exact_size(vec2(inner, 1.0), Sense::hover());
                ui.painter().hline(area.shrink(PAD).x_range(), r.center().y, border);
            }
            for start in (first..first + count).step_by(columns) {
                ui.horizontal(|ui| (start..first + count).take(columns).for_each(|i| add(ui, i)));
            }
            first += count;
        }
    });
}

pub fn sep(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(1.0, 22.0), Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), Stroke::new(1.0_f32, theme::BORDER));
}

/// A small hint label (e.g. "Levels") for use inside a group.
pub fn hint(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).size(12.0).color(theme::HINT));
}

/// Scroll-wheel notches over `r`: +1 for a notch up, -1 for one down. The scroll is consumed, and the
/// plain wheel is kept from the lanes' vertical scroll while the pointer is over `r`.
pub fn wheel(ui: &Ui, r: &Response) -> i32 {
    if !r.hovered() {
        return 0;
    }
    crate::nav::own_plain_wheel(ui.ctx(), r.rect);
    ui.input_mut(|i| {
        // The unsmoothed notch. With Shift the wheel scrolls sideways.
        let y: f32 = i
            .events
            .iter()
            .filter_map(|e| match e {
                egui::Event::MouseWheel { delta, modifiers, .. } if !modifiers.shift => Some(delta.y),
                _ => None,
            })
            .sum();
        i.events.retain(|e| !matches!(e, egui::Event::MouseWheel { .. }));
        i.smooth_scroll_delta = Vec2::ZERO;
        y.signum() as i32 * i32::from(y != 0.0)
    })
}

/// The item the wheel over `r` moves to from `selected` in a list of `len`: up goes to the previous one.
pub fn wheel_pick(ui: &Ui, r: &Response, selected: usize, len: usize) -> Option<usize> {
    match wheel(ui, r) {
        0 => None,
        w => selected.checked_add_signed(-w as isize).filter(|n| *n < len),
    }
}

/// Moves `value` by the wheel over `r`: by `step` per notch, or by the ratio `1 + step` when `log`.
/// Returns whether it changed.
pub fn wheel_value(ui: &Ui, r: &Response, value: &mut f32, range: &std::ops::RangeInclusive<f32>, step: f32, log: bool) -> bool {
    let w = wheel(ui, r);
    if w == 0 {
        return false;
    }
    let next = if log { *value * (1.0 + step).powi(w) } else { ((*value / step).round() + w as f32) * step };
    let next = next.clamp(*range.start(), *range.end());
    let changed = next != *value;
    *value = next;
    changed
}

/// Whether the popup of the field called `id` is open.
pub fn field_open(ui: &Ui, id: &str) -> bool {
    is_open(ui.ctx(), uid(("kit_popup", id)))
}

/// A dropdown field: optional icon, text, chevron.
pub struct Field<'a> {
    text: &'a str,
    tip: &'a str,
    icon: Option<&'a str>,
    width: Option<f32>,
    sample: Option<f32>,
    reset: Option<usize>,
}

impl<'a> Field<'a> {
    pub fn new(text: &'a str, tip: &'a str) -> Self {
        Self { text, tip, icon: None, width: None, sample: None, reset: None }
    }

    pub fn icon(mut self, name: &'a str) -> Self {
        self.icon = Some(name);
        self
    }

    /// A fixed width keeps the field from jumping as its text changes.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    /// Sizes the field for the widest of `samples` (and its own text) so it never changes width.
    pub fn fit(mut self, ui: &Ui, samples: &[impl AsRef<str>]) -> Self {
        self.sample = Some(longest(samples).map_or(0.0, |s| text_width(ui, s)));
        self
    }

    fn paint(&self, ui: &mut Ui) -> Response {
        let galley = ui.painter().layout_no_wrap(self.text.to_owned(), medium13(), theme::TEXT);
        let text_w = galley.size().x.max(self.sample.unwrap_or(0.0));
        let width = self.width.unwrap_or_else(|| 14.0 + self.icon.map_or(0.0, |_| 22.0) + text_w + 10.0 + 16.0 + 10.0);
        let (rect, r) = ui.allocate_exact_size(vec2(width, BUTTON), Sense::click());
        let edge = if r.hovered() { theme::BORDER_STRONG } else { theme::BORDER };
        let radius = CornerRadius::same(theme::CONTROL_RADIUS);
        ui.painter().rect(rect, radius, theme::INPUT_BG, Stroke::new(1.0_f32, edge), StrokeKind::Inside);
        if r.has_focus() {
            ui.painter().rect_stroke(rect.expand(1.0), radius, theme::focus_ring(), StrokeKind::Outside);
        }
        let mut x = rect.left() + 14.0;
        if let Some(name) = self.icon {
            icon_tinted(ui, name, Rect::from_center_size(pos2(x + 8.0, rect.center().y), vec2(16.0, 16.0)), 16.0, Color32::WHITE);
            x += 22.0;
        }
        ui.painter().galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, theme::TEXT);
        icon_tinted(ui, "chevron-down", Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), vec2(16.0, 16.0)), 16.0, Color32::WHITE);
        labelled(r, self.tip)
    }

    /// The item a double-click on a [`Self::dropdown`] goes back to.
    pub fn reset(mut self, index: usize) -> Self {
        self.reset = Some(index);
        self
    }

    /// A numeric field over `value`: a slider popup under it, the wheel over it, double-click to reset.
    pub fn slider(self, ui: &mut Ui, id: &str, value: &mut f32, lo: &str, hi: &str, scale: Scale) -> Response {
        let mut moved = *value;
        let (r, _) = self.popup(ui, id, |ui| slider_popup(ui, &mut moved, lo, hi, &scale));
        wheel_value(ui, &r, &mut moved, &scale.range, scale.step, scale.log);
        reset_on_double_click(ui, &r, &mut moved, scale.default);
        *value = moved;
        r
    }

    /// A field that opens `contents` (any widgets) under it. Returns the field and the popup's result when open.
    pub fn popup<R>(self, ui: &mut Ui, id: &str, contents: impl FnOnce(&mut Ui) -> R) -> (Response, Option<R>) {
        let r = self.paint(ui);
        let id = uid(("kit_popup", id));
        if r.clicked() {
            toggle(ui.ctx(), id);
        }
        let inner = popup(ui, id, &r, false, contents);
        (r, inner)
    }

    /// A field that opens a list of `items` and returns the index picked, by click or by the wheel over
    /// the field. Right-clicks are left to the caller (see the returned response).
    pub fn dropdown(self, ui: &mut Ui, id: &str, items: &[String], selected: Option<usize>) -> (Response, Option<usize>) {
        let reset = self.reset;
        let r = self.fit(ui, items).paint(ui);
        let id = uid(("kit_popup", id));
        if r.clicked() {
            toggle(ui.ctx(), id);
        }
        let mut picked = menu(ui, id, &r, false, r.rect.width(), |ui| list_rows(ui, items, selected)).flatten();
        if double_clicked(&r) && reset.is_some() {
            picked = reset;
        }
        if picked.is_some() {
            close(ui.ctx(), id);
        } else if let Some(i) = selected {
            picked = wheel_pick(ui, &r, i, items.len());
        }
        (r, picked)
    }
}

/// The item with the most characters: the one to measure when sizing a menu (one layout call, not one per item).
fn longest<S: AsRef<str>>(items: &[S]) -> Option<&str> {
    items.iter().map(AsRef::as_ref).max_by_key(|t| t.chars().count())
}

/// Popup contents for a slider field: `lo` hint, the [`slider`], `hi` hint.
fn slider_popup(ui: &mut Ui, value: &mut f32, lo: &str, hi: &str, scale: &Scale) {
    ui.horizontal(|ui| {
        hint(ui, lo);
        slider(ui, value, scale);
        hint(ui, hi);
    });
}

/// Key set when a [`text_field`] consumed Enter or Escape, so the host screen does not treat it as its own.
pub const KEY_USED: &str = "form_key_used";
pub const SMALL_R: u8 = 6;
pub const ROUND: CornerRadius = CornerRadius::same(SMALL_R);

fn text_w13(ui: &Ui, text: &str) -> f32 {
    ui.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font13(), Color32::WHITE).size().x)
}

pub fn fix_size(ui: &mut Ui, size: Vec2) {
    ui.set_min_size(size);
    ui.set_max_size(size);
}

/// Allocates a clickable rounded box and lets `content` paint into it.
pub fn pill(ui: &mut Ui, size: Vec2, radius: CornerRadius, fill: Color32, edge: Color32, enabled: bool, content: impl FnOnce(&Painter, Rect)) -> egui::Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let fill = if enabled && resp.hovered() { theme::BORDER } else { fill };
    ui.painter().rect(rect, radius, fill, Stroke::new(1.0_f32, edge), StrokeKind::Inside);
    content(ui.painter(), rect);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

pub fn chevron(p: &Painter, c: Pos2) {
    p.add(Shape::line(vec![c + Vec2::new(-4.0, -2.0), c + Vec2::new(0.0, 2.0), c + Vec2::new(4.0, -2.0)], Stroke::new(1.6_f32, theme::HINT)));
}

pub fn font13() -> FontId {
    FontId::new(13.0, FontFamily::Proportional)
}

#[derive(Clone, Copy)]
pub struct Dd {
    pub height: f32,
    pub radius: CornerRadius,
    pub right: bool,
    /// The item a double-click goes back to.
    pub reset: Option<usize>,
}

impl Dd {
    pub const LEFT: Self = Self { height: 28.0, radius: ROUND, right: false, reset: None };
    pub const RIGHT: Self = Self { height: 28.0, radius: ROUND, right: true, reset: None };
}

/// Button with a label and chevron that opens a list (selected item dotted and bold, menu as wide
/// as its widest item, right-aligned under the button when `d.right`); `width` None fits the label.
pub fn dropdown(ui: &mut Ui, salt: &str, label: &str, width: Option<f32>, items: &[String], selected: Option<usize>, d: Dd) -> Option<usize> {
    let w = width.unwrap_or_else(|| text_w13(ui, label) + 8.0 + 6.0 + 12.0 + 8.0);
    let resp = pill(ui, Vec2::new(w, d.height), d.radius, theme::PANEL_BG, theme::BORDER, true, |p, r| {
        if label.is_empty() {
            chevron(p, r.center());
        } else {
            p.text(Pos2::new(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, label, font13(), theme::TEXT);
            chevron(p, Pos2::new(r.right() - 12.0, r.center().y));
        }
    });
    let id = ui.make_persistent_id((salt, "dropdown"));
    if resp.clicked() {
        toggle(ui.ctx(), id);
    }
    let mut picked = menu(ui, id, &resp, d.right, w, |ui| list_rows(ui, items, selected)).flatten();
    if double_clicked(&resp) && d.reset.is_some() {
        picked = d.reset;
    }
    if picked.is_some() {
        close(ui.ctx(), id);
    }
    picked
}

/// Size and behaviour of a [`text_field`]; `left`/`right` are the inner paddings around its contents.
pub struct FieldOpts<'a> {
    pub width: f32,
    pub height: f32,
    pub invalid: bool,
    pub left: i8,
    pub right: i8,
    pub commit: &'a dyn Fn(&str) -> Option<String>,
    /// Tooltip of the whole field (empty: none).
    pub tip: &'a str,
    /// Shown while the field is empty.
    pub placeholder: &'a str,
}

/// Text box in a rounded frame with a leading widget and trailing widgets (added right to left).
/// Enter commits (and normalises through `commit`), Escape restores the text from when the field
/// got the caret; both release the caret and tell the form not to treat the key as its own.
pub fn text_field(ui: &mut Ui, o: FieldOpts, leading: impl FnOnce(&mut Ui), text: &mut String, trailing: impl FnOnce(&mut Ui)) -> egui::Response {
    let mut frame = Frame::new().fill(theme::INPUT_BG).corner_radius(CornerRadius::same(theme::CONTROL_RADIUS)).inner_margin(Margin { left: o.left, right: o.right, top: 0, bottom: 0 }).begin(ui);
    let inner = &mut frame.content_ui;
    fix_size(inner, Vec2::new(o.width - f32::from(o.left) - f32::from(o.right) - 2.0, o.height - 2.0));
    // The edit would otherwise make the frame at least `interact_size.y` tall, plus its stroke.
    inner.spacing_mut().interact_size.y = 0.0;
    let edit = inner
        .with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            leading(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                trailing(ui);
                let w = ui.available_width();
                ui.add(TextEdit::singleline(text).hint_text(o.placeholder).frame(Frame::NONE).margin(Margin::ZERO).desired_width(w).align(Align2::LEFT_CENTER))
            })
            .inner
        })
        .inner;
    finish_edit(ui, &edit, text, o.commit);
    let edge = if o.invalid {
        theme::ERROR
    } else if edit.has_focus() {
        theme::accent()
    } else {
        theme::BORDER
    };
    frame.frame.stroke = Stroke::new(1.0_f32, edge);
    let outer = frame.end(ui);
    if !o.tip.is_empty() {
        if edit.hovered() {
            edit.clone().tip(o.tip);
        } else {
            outer.tip(o.tip);
        }
    }
    edit
}

fn finish_edit(ui: &Ui, edit: &egui::Response, text: &mut String, commit: &dyn Fn(&str) -> Option<String>) {
    let key = uid("field_original").with(edit.id);
    if edit.gained_focus() {
        ui.data_mut(|d| d.insert_temp(key, text.clone()));
    }
    if !edit.lost_focus() {
        return;
    }
    let (esc, enter) = ui.input(|i| (i.key_pressed(Key::Escape), i.key_pressed(Key::Enter)));
    if esc {
        if let Some(original) = ui.data(|d| d.get_temp::<String>(key)) {
            *text = original;
        }
    } else if let Some(normal) = commit(text) {
        *text = normal;
    }
    if esc || enter {
        ui.data_mut(|d| d.insert_temp(uid(KEY_USED), true));
        ui.input_mut(|i| {
            i.consume_key(egui::Modifiers::NONE, Key::Escape);
            i.consume_key(egui::Modifiers::NONE, Key::Enter);
        });
    }
}

/// A shape kept in egui memory under `key` while `same(&inputs)` holds (`same` must not touch `ctx` data); otherwise `build`
/// returns the new inputs and shape.
pub(crate) fn memo_shape<K: Clone + Send + Sync + 'static>(ctx: &egui::Context, key: Id, same: impl FnOnce(&K) -> bool, build: impl FnOnce() -> (K, egui::Shape)) -> egui::Shape {
    let hit = ctx.data_mut(|d| match d.get_temp_mut_or_default::<Option<(K, egui::Shape)>>(key) {
        Some((k, shape)) if same(k) => Some(shape.clone()),
        _ => None,
    });
    hit.unwrap_or_else(|| {
        let (k, shape) = build();
        ctx.data_mut(|d| *d.get_temp_mut_or_default::<Option<(K, egui::Shape)>>(key) = Some((k, shape.clone())));
        shape
    })
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/ui/kit.rs"]
mod tests;
