//! The tab strip: tabs share the room down to a minimum width, then scroll, between two arrows. `+` follows
//! the strip.

use egui::text::{LayoutJob, TextWrapping};
use egui::{pos2, vec2, Align2, Color32, CornerRadius, FontId, Id, PointerButton, Pos2, Rect, Shape, Stroke, Ui};

use super::{bar_button, TabEvent, TabItem};
use crate::tabs::TabId;
use crate::{kit, theme};

const TAB_MAX_W: f32 = 220.0;
const TAB_MIN_W: f32 = 104.0;
const PLUS_W: f32 = 36.0;
const TOP: f32 = 6.0;
const CLOSE: f32 = 22.0;
const PAD: f32 = 10.0;
const AUTOSCROLL: f32 = 600.0;
const ARROW_W: f32 = 32.0;
/// Seconds an arrow is held before it scrolls continuously.
const REPEAT_DELAY: f64 = 0.4;

#[derive(Clone, Copy, Default)]
struct State {
    scroll: f32,
    /// What the active tab was last scrolled into view for.
    revealed: Option<(TabId, usize, f32)>,
    /// The dragged tab and the pointer's offset from its left edge.
    drag: Option<(TabId, f32)>,
}

pub(super) fn show(ui: &mut Ui, area: Rect, tabs: &[TabItem], active: TabId, events: &mut Vec<TabEvent>) {
    let state_id = Id::unique("title_bar_strip");
    let mut state: State = ui.data(|d| d.get_temp(state_id)).unwrap_or_default();
    let room = (area.width() - PLUS_W).max(0.0);
    let overflow = TAB_MIN_W * tabs.len() as f32 > room;
    let arrow_w = if overflow { ARROW_W } else { 0.0 };
    let room = (room - 2.0 * arrow_w).max(0.0);
    let width = (room / tabs.len().max(1) as f32).clamp(TAB_MIN_W, TAB_MAX_W);
    let total = width * tabs.len() as f32;
    let view = Rect::from_min_size(area.min + vec2(arrow_w, 0.0), vec2(total.min(room), area.height()));
    let max_scroll = (total - view.width()).max(0.0);

    if ui.rect_contains_pointer(view) && max_scroll > 0.0 {
        let delta = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta));
        state.scroll -= delta.x + delta.y;
    }
    let reveal = (active, tabs.len(), view.width());
    if state.revealed != Some(reveal) {
        state.revealed = Some(reveal);
        if let Some(i) = tabs.iter().position(|t| t.id == active) {
            let left = i as f32 * width;
            state.scroll = state.scroll.min(left).max(left + width - view.width());
        }
    }
    state.scroll = state.scroll.clamp(0.0, max_scroll);
    let button_y = area.top() + TOP + (area.height() - TOP) / 2.0;
    if overflow {
        for (dir, x) in [(-1.0, view.left() - ARROW_W / 2.0), (1.0, view.right() + ARROW_W / 2.0)] {
            arrow(ui, pos2(x, button_y), dir, &mut state.scroll, width, max_scroll);
        }
    }

    // The dragged tab comes last, to be drawn over the others.
    let dragged = state.drag.map(|d| d.0);
    let mut order: Vec<usize> = (0..tabs.len()).collect();
    order.sort_by_key(|&i| Some(tabs[i].id) == dragged);
    let mut drag = None;
    for i in order {
        let tab = &tabs[i];
        let mut left = view.left() + i as f32 * width - state.scroll;
        let floating = state.drag.filter(|d| d.0 == tab.id).zip(ui.input(|i| i.pointer.interact_pos()));
        if let Some(((_, grab), pointer)) = floating {
            left = (pointer.x - grab).clamp(view.left(), (view.right() - width).max(view.left()));
        }
        let rect = Rect::from_min_max(pos2(left, area.top() + TOP), pos2(left + width, area.bottom()));
        let visible = rect.intersect(view);
        if !visible.is_positive() {
            continue;
        }
        let id = Id::unique(("title_bar_tab", tab.id));
        let r = bar_button(ui, visible, id, tab.title);
        let hovered = ui.rect_contains_pointer(visible) && state.drag.is_none();
        // No separator against the active or hovered tab on the right.
        let next = Rect::from_min_size(pos2(rect.right(), rect.top()), rect.size()).intersect(view);
        let separator = tabs.get(i + 1).is_some_and(|n| n.id != active && !(state.drag.is_none() && next.is_positive() && ui.rect_contains_pointer(next)));
        paint_tab(ui, view, rect, tab, tab.id == active, hovered || floating.is_some(), separator);

        let close_rect = Rect::from_center_size(pos2(rect.right() - PAD - CLOSE / 2.0 + 4.0, rect.center().y), vec2(CLOSE, CLOSE));
        let close_visible = close_rect.intersect(view);
        let mut close_hot = false;
        if close_visible.is_positive() {
            let close = bar_button(ui, close_visible, id.with("close"), "Close tab");
            close_hot = close.hovered() || close.is_pointer_button_down_on();
            let p = ui.painter().with_clip_rect(view);
            if close_hot {
                p.rect_filled(close_rect, CornerRadius::same(kit::SMALL_R), theme::BORDER_STRONG);
            }
            let c = close_rect.center();
            if tab.unsaved && !hovered && !close_hot {
                p.circle_filled(c, 4.0, theme::accent());
            } else {
                let stroke = Stroke::new(1.0_f32, if tab.id == active || hovered { theme::TEXT } else { theme::HINT });
                p.line_segment([c + vec2(-4.0, -4.0), c + vec2(4.0, 4.0)], stroke);
                p.line_segment([c + vec2(-4.0, 4.0), c + vec2(4.0, -4.0)], stroke);
            }
            if close.clicked() || close.middle_clicked() {
                events.push(TabEvent::Close(tab.id));
            }
        }

        // Selected on press, as in Notepad.
        if r.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed()) && tab.id != active {
            events.push(TabEvent::Select(tab.id));
        }
        if r.middle_clicked() {
            events.push(TabEvent::Close(tab.id));
        }
        if r.drag_started_by(PointerButton::Primary) {
            let grab = ui.input(|i| i.pointer.press_origin()).map_or(width / 2.0, |p| p.x - rect.left());
            drag = Some((tab.id, grab));
        }
        if let Some((_, pointer)) = floating.filter(|_| r.dragged_by(PointerButton::Primary)) {
            drag = state.drag;
            // The position its centre is over.
            let to = ((left + width / 2.0 - view.left() + state.scroll) / width).max(0.0) as usize;
            let to = to.min(tabs.len() - 1);
            if to != i {
                events.push(TabEvent::Move(tab.id, to));
            }
            let past = (pointer.x - view.right()).max(0.0) + (pointer.x - view.left()).min(0.0);
            if max_scroll > 0.0 && past != 0.0 {
                state.scroll = (state.scroll + past.signum() * AUTOSCROLL * ui.input(|i| i.stable_dt)).clamp(0.0, max_scroll);
                ui.ctx().request_repaint();
            }
        }

        let r = if close_hot || state.drag.is_some() { r } else { r.on_hover_text(tab.tooltip) };
        r.context_menu(|ui| {
            let after = i + 1 < tabs.len();
            for (label, enabled, event) in [("Close tab", true, TabEvent::Close(tab.id)), ("Close other tabs", tabs.len() > 1, TabEvent::CloseOthers(tab.id)), ("Close tabs to the right", after, TabEvent::CloseRight(tab.id))] {
                if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                    events.push(event);
                    ui.close();
                }
            }
        });
    }
    state.drag = drag;
    ui.data_mut(|d| d.insert_temp(state_id, state));

    let plus = Rect::from_center_size(pos2(view.right() + arrow_w + PLUS_W / 2.0, button_y), vec2(28.0, 28.0));
    let r = bar_button(ui, plus, ui.scope_id().with("new_tab"), "New tab");
    kit::button_bg(ui, plus, r.hovered(), r.has_focus(), false, None, kit::SMALL_R);
    let c = plus.center();
    let stroke = Stroke::new(1.0_f32, theme::TEXT);
    ui.painter().line_segment([c - vec2(5.0, 0.0), c + vec2(5.0, 0.0)], stroke);
    ui.painter().line_segment([c - vec2(0.0, 5.0), c + vec2(0.0, 5.0)], stroke);
    if r.on_hover_text("New tab (Ctrl+N)").clicked() {
        events.push(TabEvent::New);
    }
}

/// Scrolls by one tab on press (`dir` -1 left, 1 right), then continuously while held.
fn arrow(ui: &mut Ui, centre: Pos2, dir: f32, scroll: &mut f32, step: f32, max: f32) {
    let rect = Rect::from_center_size(centre, vec2(ARROW_W - 4.0, 28.0));
    let label = if dir < 0.0 { "Scroll tabs left" } else { "Scroll tabs right" };
    let r = bar_button(ui, rect, Id::unique(("title_bar_arrow", dir > 0.0)), label);
    let enabled = if dir < 0.0 { *scroll > 0.0 } else { *scroll < max };
    if enabled && r.is_pointer_button_down_on() {
        let (pressed, held, dt) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.press_start_time().is_some_and(|t| i.time - t > REPEAT_DELAY), i.stable_dt));
        let by = if pressed { step } else if held { AUTOSCROLL * dt } else { 0.0 };
        *scroll = (*scroll + dir * by).clamp(0.0, max);
        ui.ctx().request_repaint();
    }
    kit::button_bg(ui, rect, enabled && r.hovered(), r.has_focus(), false, None, kit::SMALL_R);
    let at = |x: f32, y: f32| centre + vec2(dir * x, y);
    let color = if enabled { theme::TEXT } else { theme::HINT.gamma_multiply(0.5) };
    ui.painter().add(Shape::convex_polygon(vec![at(-2.5, -4.5), at(3.5, 0.0), at(-2.5, 4.5)], color, Stroke::NONE));
    r.on_hover_text(label);
}

/// The active tab takes the colour of the window under the bar.
fn paint_tab(ui: &Ui, clip: Rect, rect: Rect, tab: &TabItem, active: bool, hovered: bool, separator: bool) {
    let p = ui.painter().with_clip_rect(clip);
    let radius = CornerRadius { nw: theme::CONTROL_RADIUS, ne: theme::CONTROL_RADIUS, sw: 0, se: 0 };
    let fill = match (active, hovered) {
        (true, _) => theme::WINDOW_BG,
        (_, true) => theme::PANEL_BG,
        _ => Color32::TRANSPARENT,
    };
    p.rect_filled(rect, radius, fill);
    if active {
        p.rect_filled(Rect::from_min_size(rect.min, vec2(rect.width(), 2.0)), CornerRadius { nw: theme::CONTROL_RADIUS, ne: theme::CONTROL_RADIUS, sw: 0, se: 0 }, theme::accent());
    }
    if separator && !active && !hovered {
        p.vline(rect.right() - 0.5, rect.top() + 8.0..=rect.bottom() - 8.0, Stroke::new(1.0_f32, theme::BORDER));
    }
    let room = rect.width() - 2.0 * PAD - CLOSE;
    let color = if active { theme::TEXT } else { theme::HINT };
    let mut job = LayoutJob::simple_singleline(tab.title.to_owned(), FontId::proportional(12.5), color);
    job.wrap = TextWrapping::truncate_at_width(room);
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let at = Align2::LEFT_CENTER.anchor_size(pos2(rect.left() + PAD, rect.center().y), galley.size());
    p.galley(at.min, galley, color);
}
