//! Measure grid overlay: draws the tempo grid over a timeline rect and turns user edits into
//! `GridEvent`s. Wheel and navigation input belong to the navigation layer, not to this widget.

mod drag;
mod draw;
mod event;
mod header;
mod repeat_controls;
mod lines;
mod style;

use egui::{pos2, vec2, Context, CursorIcon, Id, LayerId, Order, PointerButton, Rect, Response, Sense, Ui};
use fretscribe_core::{Measure, NotePolicy, SnapGrid, TempoMap, TimeSignature};

use crate::kit;
use crate::view::{TimelineView, MEASURE_HEADER_H};

pub use drag::{drag_limits, dragged_start};
pub use draw::{line_rect, Dots, LineBatch};
pub use event::GridEvent;
pub use header::{confidence_color, HeaderData};
pub use lines::{is_triplet, visible_lines, GridLine, LineKind, MIN_MAIN_BEAT_PX, MIN_SUBDIVISION_PX};
pub use style::GridStyle;

/// The layer of the bar lines, which the repeat bars are added to.
const BARS_LAYER: &str = "grid_bars";

/// The layer of the bar lines, above the panels and below popups: what must sit under the bar lines (dimming,
/// separators) is painted into it first, what goes with them (repeat signs) after.
pub fn bars_painter(ctx: &Context) -> egui::Painter {
    ctx.layer_painter(LayerId::new(Order::Middle, kit::uid(BARS_LAYER)))
}
const HIT_HALF_WIDTH: f32 = 4.0;
const MIN_MOVE_SEC: f64 = 1e-6;
/// A point this close to a barline is the barline's.
const POINT_MATCH_SEC: f64 = 0.05;
const DOTS: Dots = Dots { width_px: 1.0, dot_px: 2.0, gap_px: 3.0 };

#[derive(Clone, Copy, Debug, PartialEq)]
struct DragState {
    measure_id: u64,
    grab_offset_sec: f64,
    current_start_sec: f64,
}

pub struct GridOverlay<'a> {
    tempo: &'a TempoMap,
    view: &'a TimelineView,
    snap: &'a SnapGrid,
    policy: NotePolicy,
    style: GridStyle,
    passthrough: Option<Rect>,
    header: Option<header::HeaderData>,
    editable: bool,
    points: &'a [f64],
    /// Where the bar lines end (the grid's own rect ends sooner): they are one line through the panels below.
    span_bottom: Option<f32>,
}

impl<'a> GridOverlay<'a> {
    pub fn new(tempo: &'a TempoMap, view: &'a TimelineView, snap: &'a SnapGrid) -> Self {
        Self {
            tempo,
            view,
            snap,
            policy: NotePolicy::default(),
            style: GridStyle::default(),
            passthrough: None,
            header: None,
            editable: true,
            points: &[],
            span_bottom: None,
        }
    }

    pub fn span_bottom(mut self, bottom: f32) -> Self {
        self.span_bottom = Some(bottom);
        self
    }

    /// The application's current policy; holding Alt while dragging uses the other one.
    pub fn note_policy(mut self, policy: NotePolicy) -> Self {
        self.policy = policy;
        self
    }

    pub fn style(mut self, style: GridStyle) -> Self {
        self.style = style;
        self
    }


    /// Off: no user action changes measures (selecting, looping and seeking still work).
    pub fn editable(mut self, editable: bool) -> Self {
        self.editable = editable;
        self
    }

    /// The barlines the user placed, drawn while editable.
    pub fn points(mut self, points: &'a [f64]) -> Self {
        self.points = points;
        self
    }

    /// Adds the measure header band.
    pub fn with_header(mut self, data: HeaderData) -> Self {
        self.header = Some(data);
        self
    }

    /// An area (the note-drawing spectrogram) where the grid takes no mouse input at all, so notes
    /// can be drawn across measure lines.
    pub fn passthrough(mut self, area: Option<Rect>) -> Self {
        self.passthrough = area;
        self
    }

    pub fn show(self, ui: &mut Ui, rect: Rect) -> Vec<GridEvent> {
        let mut events = Vec::new();
        if self.tempo.is_empty() || rect.width() <= 0.0 || rect.height() <= 0.0 {
            return events;
        }
        let ctx = ui.ctx().clone();
        let id = kit::uid("measure_grid");
        let lines = visible_lines(self.tempo, self.view, self.snap, rect.width());
        self.bar_hits(ui, rect, rect, 0, &mut events);
        let drag = ctx.data(|d| d.get_temp::<DragState>(id.with("drag")));
        if !ui.input(|i| i.pointer.any_down()) {
            ctx.data_mut(|d| d.remove::<DragState>(id.with("drag")));
        }

        let painter = ui.painter_at(rect);
        let ppp = ctx.pixels_per_point();
        painter.add(kit::memo_shape(
            &ctx,
            id.with("lines"),
            |(r, p, l, st): &(Rect, f32, Vec<GridLine>, GridStyle)| *r == rect && *p == ppp && *l == lines && *st == self.style,
            || ((rect, ppp, lines.clone(), self.style.clone()), self.line_shape(&ctx, rect, &lines)),
        ));
        let span = Rect::from_min_max(rect.min, pos2(rect.max.x, self.span_bottom.unwrap_or(rect.bottom()).max(rect.bottom())));
        bars_painter(&ctx).with_clip_rect(span).add(self.bar_shape(&ctx, span, &lines, drag));
        if let Some(data) = self.header {
            self.header(ui, id, rect, data, &mut events);
        }
        if self.editable {
            self.paint_points(&painter, rect);
        }
        if let Some(drag) = drag {
            self.drag_tooltip(ui, id, &drag);
        }
        events
    }

    /// `hit` minus the passthrough area: up to two vertical pieces.
    fn hit_parts(&self, hit: Rect) -> Vec<Rect> {
        let parts = match self.passthrough.filter(|p| p.intersects(hit)) {
            None => vec![hit],
            Some(p) => vec![
                Rect::from_min_max(hit.min, pos2(hit.max.x, p.top().max(hit.top()))),
                Rect::from_min_max(pos2(hit.min.x, p.bottom().min(hit.bottom())), hit.max),
            ],
        };
        parts.into_iter().filter(|r| r.width() > 0.0 && r.height() > 0.0).collect()
    }

    fn paint_points(&self, painter: &egui::Painter, rect: Rect) {
        let mut dots = LineBatch::new(painter.ctx().pixels_per_point());
        let base = rect.top() + MEASURE_HEADER_H;
        for x in self.points.iter().map(|&sec| self.x_of(rect, sec)).filter(|x| (rect.left()..=rect.right()).contains(x)) {
            dots.dotted(x, base, rect.bottom(), DOTS, self.style.ghost);
            let mark = vec![pos2(x, base - 7.0), pos2(x + 5.0, base), pos2(x - 5.0, base)];
            painter.add(egui::Shape::convex_polygon(mark, self.style.ghost, egui::Stroke::NONE));
        }
        painter.add(dots.into_shape());
    }

    /// Only the measure lines, in the grid's own style and thickness, for panels that share the
    /// timeline (sheet, tab) but draw no barlines of their own. Takes no input.
    pub fn paint_measure_lines(painter: &egui::Painter, tempo: &TempoMap, view: &TimelineView, rect: Rect) {
        let style = GridStyle::default();
        let mut batch = LineBatch::new(painter.ctx().pixels_per_point());
        for m in tempo.measures() {
            let x = rect.left() + view.sec_to_x(m.start_sec);
            if x >= rect.left() && x <= rect.right() {
                batch.solid(x, rect.top(), rect.bottom(), 2.0, style.measure);
            }
        }
        painter.add(batch.into_shape());
    }

    fn x_of(&self, rect: Rect, sec: f64) -> f32 {
        rect.left() + self.view.sec_to_x(sec)
    }

    fn edit_policy(&self, ui: &Ui) -> NotePolicy {
        if ui.input(|i| i.modifiers.alt) {
            self.policy.inverted()
        } else {
            self.policy
        }
    }

    fn line_shape(
        &self,
        ctx: &Context,
        rect: Rect,
        lines: &[GridLine],
    ) -> egui::Shape {
        let style = &self.style;
        let mut batch = LineBatch::new(ctx.pixels_per_point());
        let (top, bottom) = (rect.top(), rect.bottom());
        let mut ordered: Vec<&GridLine> = lines.iter().filter(|l| l.kind != LineKind::Measure).collect();
        ordered.sort_by_key(|l| l.kind);
        for line in ordered {
            let x = self.x_of(rect, line.sec);
            match line.kind {
                LineKind::Straight => batch.solid(x, top, bottom, 1.0, style.straight),
                LineKind::Triplet => batch.dotted(x, top, bottom, DOTS, style.triplet),
                _ => batch.solid(x, top, bottom, 1.0, style.main_beat),
            }
        }
        batch.into_shape()
    }

    /// The bar lines (and the one being dragged) over `span`, in one piece.
    fn bar_shape(&self, ctx: &Context, span: Rect, lines: &[GridLine], drag: Option<DragState>) -> egui::Shape {
        let mut batch = LineBatch::new(ctx.pixels_per_point());
        for line in lines.iter().filter(|l| l.kind == LineKind::Measure) {
            let x = self.x_of(span, line.sec);
            batch.solid(x, span.top(), span.bottom(), 2.0, self.style.measure);
        }
        if let Some(drag) = drag {
            batch.solid(self.x_of(span, drag.current_start_sec), span.top(), span.bottom(), 2.0, self.style.ghost);
        }
        batch.into_shape()
    }

    /// The bar lines' mouse input over `area`, a part of the full height whose x origin is `rect`'s: a
    /// click seeks, a drag moves the measure. Only while the measures are edited. 
    pub fn bar_hits(&self, ui: &mut Ui, rect: Rect, area: Rect, region: u8, events: &mut Vec<GridEvent>) {
        let (ctx, id) = (ui.ctx().clone(), kit::uid("measure_grid"));
        for line in visible_lines(self.tempo, self.view, self.snap, rect.width()).iter().filter(|l| self.editable && l.kind == LineKind::Measure) {
            let Some(measure) = self.tempo.measures().get(line.measure) else { continue };
            let x = self.x_of(rect, line.sec);
            let hit = Rect::from_min_max(pos2(x - HIT_HALF_WIDTH, area.top()), pos2(x + HIT_HALF_WIDTH, area.bottom())).intersect(area);
            for (k, hit) in self.hit_parts(hit).into_iter().enumerate() {
                let response = ui.interact(hit, id.with(("line", measure.id, region, k)), Sense::click_and_drag());
                let frozen = barline_locked(self.tempo.measures(), line.measure);
                if response.hovered() || response.dragged() {
                    ctx.set_cursor_icon(if frozen { CursorIcon::NotAllowed } else { CursorIcon::ResizeHorizontal });
                }
                if !frozen {
                    self.track_drag(ui, id, rect, &response, line.measure, events);
                }
                // Under the header, a click on a barline moves the play head like anywhere else.
                if !kit::clicks_swallowed(&ctx) {
                    if let Some(p) = response.interact_pointer_pos().filter(|p| response.clicked() && p.y >= rect.top() + MEASURE_HEADER_H) {
                        events.push(GridEvent::SeekRequested(self.view.x_to_sec(p.x - rect.left())));
                    }
                    kit::context_menu(&response, |ui| self.context_menu(ui, line.measure, events));
                }
            }
        }
    }

    fn track_drag(
        &self,
        ui: &Ui,
        id: Id,
        rect: Rect,
        response: &Response,
        index: usize,
        events: &mut Vec<GridEvent>,
    ) {
        let ctx = ui.ctx();
        let drag_id = id.with("drag");
        let Some(measure) = self.tempo.measures().get(index) else { return };

        if response.drag_started() {
            let origin = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| response.interact_pointer_pos());
            let Some(origin) = origin else { return };
            let state = DragState {
                measure_id: measure.id,
                grab_offset_sec: self.view.x_to_sec(origin.x - rect.left()) - measure.start_sec,
                current_start_sec: measure.start_sec,
            };
            ctx.data_mut(|d| d.insert_temp(drag_id, state));
        }
        let Some(mut state) = ctx.data(|d| d.get_temp::<DragState>(drag_id)) else { return };
        if state.measure_id != measure.id {
            return;
        }
        if kit::drag_cancelled(ctx, PointerButton::Primary) {
            ctx.data_mut(|d| d.remove::<DragState>(drag_id));
            return;
        }

        if response.dragged() {
            let ripple = ui.input(|i| i.modifiers.command);
            if let Some(pointer) = ui.input(|i| i.pointer.latest_pos()) {
                let pointer_sec = self.view.x_to_sec(pointer.x - rect.left());
                let limits = drag_limits(self.tempo.measures(), index, ripple);
                state.current_start_sec = dragged_start(pointer_sec, state.grab_offset_sec, limits);
                ctx.data_mut(|d| d.insert_temp(drag_id, state));
            }
        }
        if response.drag_stopped() {
            ctx.data_mut(|d| d.remove::<DragState>(drag_id));
            if (state.current_start_sec - measure.start_sec).abs() > MIN_MOVE_SEC {
                events.push(GridEvent::MeasureMoved {
                    index,
                    new_start_sec: state.current_start_sec,
                    ripple: ui.input(|i| i.modifiers.command),
                    policy: self.edit_policy(ui),
                });
            }
        }
    }

    fn drag_tooltip(&self, ui: &Ui, id: Id, drag: &DragState) {
        let ctx = ui.ctx();
        let Some(pointer) = ctx.input(|i| i.pointer.latest_pos()) else { return };
        let Some(index) = self.tempo.index_of(drag.measure_id) else { return };
        let number = fretscribe_core::repeat::display_number(self.tempo.measures(), self.header.as_ref().map_or(0, |h| h.ignored), index);
        let mut text = format!("Measure {number}: {}", format_time(drag.current_start_sec));
        if ui.input(|i| i.modifiers.command) {
            text.push_str(" (following barlines move too)");
        }
        if self.edit_policy(ui) == NotePolicy::KeepAudioPosition {
            text.push_str(" (notes stay with the audio)");
        }
        kit::tooltip_at(ctx, id.with("drag_tooltip"), pointer + vec2(14.0, 18.0), &text);
    }

    fn context_menu(&self, ui: &mut Ui, index: usize, events: &mut Vec<GridEvent>) {
        if self.structure_menu(ui, index, events) {
            kit::close_current(ui.ctx());
        }
        let at = self.tempo.measures().get(index).map_or(f64::NAN, |m| m.start_sec);
        if self.points.iter().any(|p| (p - at).abs() < POINT_MATCH_SEC) {
            kit::separator(ui);
            if kit::item("Clear point").show(ui) {
                events.push(GridEvent::PointCleared { index });
                kit::close_current(ui.ctx());
            }
        }
    }

    /// The entries shared by the barline menu and the header's overflow menu. True once one was picked.
    fn structure_menu(&self, ui: &mut Ui, index: usize, events: &mut Vec<GridEvent>) -> bool {
        let measures = self.tempo.measures();
        let Some(measure) = measures.get(index) else { return false };
        let policy = self.policy;
        let split = default_split_beat(measure.time_sig);
        let entries = [
            ("Insert measure here", true, Some(GridEvent::InsertMeasure { index, policy })),
            ("Delete measure", measures.len() > 1 && !measure.locked, Some(GridEvent::DeleteMeasure { index, policy })),
            ("Split measure", !measure.locked, split.map(|at_beat| GridEvent::SplitMeasure { index, at_beat })),
            ("Merge with previous", can_merge_with_previous(measures, index), index.checked_sub(1).map(|previous| GridEvent::MergeMeasures { index: previous })),
        ];
        let mut picked = false;
        for (label, enabled, event) in entries {
            let item = kit::item(label).enabled(enabled && event.is_some());
            if (if label == "Delete measure" { item.danger() } else { item }).show(ui) {
                events.extend(event);
                picked = true;
            }
        }
        picked
    }
}

/// The barline starting measure `index` cannot move: it or the measure it ends is locked.
fn barline_locked(measures: &[Measure], index: usize) -> bool {
    measures[index.saturating_sub(1)..=index].iter().any(|m| m.locked)
}

/// Middle of the measure, rounded down to a whole number of the signature's units.
pub fn default_split_beat(sig: TimeSignature) -> Option<f64> {
    let first = sig.numerator / 2;
    (first > 0).then(|| f64::from(first) * 4.0 / f64::from(sig.denominator))
}

pub fn can_merge_with_previous(measures: &[Measure], index: usize) -> bool {
    let previous = index.checked_sub(1).and_then(|p| measures.get(p));
    match (previous, measures.get(index)) {
        (Some(a), Some(b)) => a.time_sig.denominator == b.time_sig.denominator && !a.locked && !b.locked,
        _ => false,
    }
}

pub fn format_bpm(bpm: f64) -> String {
    if (bpm - bpm.round()).abs() < 0.05 {
        format!("{}", bpm.round() as i64)
    } else {
        format!("{bpm:.1}")
    }
}

/// `m:ss.mmm`, with a leading minus for times before the start.
pub fn format_time(sec: f64) -> String {
    if !sec.is_finite() {
        return "?".to_owned();
    }
    let sign = if sec < 0.0 { "-" } else { "" };
    let total_ms = (sec.abs() * 1000.0).round() as u64;
    format!("{sign}{}:{:02}.{:03}", total_ms / 60_000, (total_ms / 1000) % 60, total_ms % 1000)
}

#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/ui/grid/header.rs"]
mod header_tests;

#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/ui/grid.rs"]
mod tests;

#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/ui/grid/headless.rs"]
mod headless;
