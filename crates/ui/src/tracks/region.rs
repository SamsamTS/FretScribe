//! Region selection on the lanes, like the overview strip: right-drag creates a region (inside the
//! region it moves it, near an edge it resizes it), a right click clears it. Read from the raw pointer
//! so it never competes with the lanes' own widgets.

use egui::{vec2, Context, Id, PointerButton, Pos2, Rect, Sense, Ui};

use crate::overview::logic::{drag_update, DragContext, DragMode, DragState, DragUpdate, HANDLE_PX};
use crate::view::{RegionSelection, TimelineView};

/// Movement under which a right button release counts as a click.
const CLICK_PX: f32 = 4.0;

pub(crate) struct RegionInput<'a> {
    pub region: Option<RegionSelection>,
    pub audio_len_sec: f64,
    /// Region edges are pulled to these (none: no snapping); Ctrl inverts `snapping`.
    pub snap: &'a [f64],
    pub snapping: bool,
}

#[derive(Clone, Copy)]
struct Active {
    drag: DragState,
    origin: Pos2,
    moved: bool,
}

/// `areas` are the lane parts where a press starts an edit; `timeline_left` is x = 0 of the view.
/// Returns the new region (`Some(None)` when cleared) when this lane changed it.
pub(crate) fn drive(ctx: &Context, id: Id, areas: &[Rect], timeline_left: f32, view: &TimelineView, input: &RegionInput) -> Option<Option<RegionSelection>> {
    let (pressed, down, pos, ctrl, shift) = ctx.input(|i| (i.pointer.button_pressed(PointerButton::Secondary), i.pointer.button_down(PointerButton::Secondary), i.pointer.latest_pos(), i.modifiers.command, i.modifiers.shift));
    let pos = pos?;
    let key = id.with("region_drag");
    let sec_at = |p: Pos2| view.x_to_sec(p.x - timeline_left);
    let mut active = ctx.data(|d| d.get_temp::<Active>(key));
    if pressed && active.is_none() && areas.iter().any(|r| r.contains(pos)) && ctx.layer_id_at(pos).is_none_or(|l| l.order <= egui::Order::Middle) {
        let sec = sec_at(pos);
        let edge = |e: f64| (view.sec_to_x(e) + timeline_left - pos.x).abs() <= HANDLE_PX;
        let mode = match input.region {
            Some(r) if edge(r.start_sec) => DragMode::RegionStart,
            Some(r) if edge(r.end_sec) => DragMode::RegionEnd,
            Some(r) if !shift && (r.start_sec..=r.end_sec).contains(&sec) => DragMode::MoveRegion,
            _ => DragMode::CreateRegion,
        };
        active = Some(Active { drag: DragState { mode, origin_sec: sec, region: input.region, view: *view }, origin: pos, moved: false });
    }
    let mut a = active?;
    if crate::kit::drag_cancelled(ctx, PointerButton::Secondary) {
        ctx.data_mut(|d| d.remove::<Active>(key));
        return (input.region != a.drag.region).then_some(a.drag.region);
    }
    let mut out = None;
    if down {
        a.moved |= (pos - a.origin).length() > CLICK_PX;
        if a.moved {
            let snap: &[f64] = if input.snapping != ctrl { input.snap } else { &[] };
            let context = DragContext { audio_len_sec: input.audio_len_sec, main_width_px: 0.0, snap };
            if let DragUpdate::Region(new) = drag_update(&a.drag, sec_at(pos), &context) {
                if input.region != Some(new) {
                    out = Some(Some(new));
                }
            }
        }
        ctx.data_mut(|d| d.insert_temp(key, a));
    } else {
        if !a.moved && input.region.is_some() {
            out = Some(None);
        }
        ctx.data_mut(|d| d.remove::<Active>(key));
    }
    out
}

/// Half-width of the grab zone around a region edge on a waveform strip.
pub(crate) const LANE_HANDLE_PX: f32 = 8.0;
const GRIP: egui::Vec2 = vec2(6.0, 18.0);

/// Draws the two edge handles of the region on a waveform `strip` and drags them with the left button, like
/// the overview's. Call it after the strip's own widgets: the zones then win over them. Returns the new
/// region when it changed (the original one when the drag is cancelled).
pub(crate) fn handles(ui: &Ui, id: Id, strip: Rect, timeline_left: f32, view: &TimelineView, input: &RegionInput) -> Option<Option<RegionSelection>> {
    let r = input.region?;
    let ctx = ui.ctx();
    let ctrl = ctx.input(|i| i.modifiers.command);
    let mut out = None;
    for (mode, sec) in [(DragMode::RegionStart, r.start_sec), (DragMode::RegionEnd, r.end_sec)] {
        let x = timeline_left + view.sec_to_x(sec);
        let zone = Rect::from_x_y_ranges(x - LANE_HANDLE_PX..=x + LANE_HANDLE_PX, strip.y_range()).intersect(strip);
        if !zone.is_positive() {
            continue;
        }
        let key = id.with(("handle", mode as u8));
        let response = ui.interact(zone, key, Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        let lit = response.hovered() || response.dragged();
        if x >= strip.left() && x <= strip.right() {
            let grip = Rect::from_center_size(egui::pos2(x, strip.center().y), GRIP);
            ui.painter().rect_filled(grip, 2.0, if lit { crate::theme::ACCENT_AMBER } else { crate::theme::ACCENT_AMBER.gamma_multiply(0.7) });
        }
        if response.drag_started_by(PointerButton::Primary) {
            let origin_sec = response.interact_pointer_pos().map_or(sec, |p| view.x_to_sec(p.x - timeline_left));
            ctx.data_mut(|d| d.insert_temp(key, DragState { mode, origin_sec, region: Some(r), view: *view }));
        }
        let Some(drag) = ctx.data(|d| d.get_temp::<DragState>(key)) else { continue };
        if response.dragged_by(PointerButton::Primary) && crate::kit::drag_cancelled(ctx, PointerButton::Primary) {
            ctx.data_mut(|d| d.remove::<DragState>(key));
            out = Some(drag.region);
        } else if response.dragged_by(PointerButton::Primary) {
            if let Some(pos) = response.interact_pointer_pos() {
                let snap: &[f64] = if input.snapping != ctrl { input.snap } else { &[] };
                let context = DragContext { audio_len_sec: input.audio_len_sec, main_width_px: 0.0, snap };
                if let DragUpdate::Region(new) = drag_update(&drag, view.x_to_sec(pos.x - timeline_left), &context) {
                    out = (input.region != Some(new)).then_some(Some(new)).or(out);
                }
            }
        }
        if response.drag_stopped() {
            ctx.data_mut(|d| d.remove::<DragState>(key));
        }
    }
    out
}

