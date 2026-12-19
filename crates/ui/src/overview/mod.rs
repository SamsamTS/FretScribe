//! Overview timeline: the whole audio in a compact strip, with the visible part of the main view,
//! the playhead and the region selection. It only reads the shared `TimelineView`; the app applies
//! the returned events.
//!
//! Interactions on the strip:
//! - left click or left drag: move the seek point (scrub). Dragging a region edge resizes the
//!   region, and dragging the viewport box pans the main view (body) or zooms it (edges); a plain
//!   click on any of them still seeks
//! - right drag: create a region; right-drag its edges to resize it, or inside it to move it
//!   (Shift+right drag always starts a new one); single right click: clear the selection
//! - the seek point and the region edges snap to the nearest snap point (measure starts by
//!   default); the viewport box does not. The magnet button toggles snapping (`snapping`), and
//!   holding Alt inverts it while dragging
//! - the ruler band on top only seeks and starts regions; the boxes never cover it
//! - odd measures have a slightly lighter background than even ones

pub(crate) mod logic;
mod ruler;
mod waveform;

#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/ui/overview/headless.rs"]
mod headless;

use std::ops::Range;

use egui::{
    pos2, vec2, Align2, Color32, CursorIcon, FontId, PointerButton, Rect, Sense, Stroke,
    StrokeKind, Ui,
};

use crate::grid::LineBatch;
use crate::view::{RegionSelection, TimelineView};

pub use logic::{
    drag_update, hit_test_primary, hit_test_secondary, measure_bands, pan, resize_left, resize_right, snap_to,
    viewport, viewport_x, DragContext, DragMode, DragState, DragUpdate, OverviewMap, HANDLE_PX,
    MIN_VIEWPORT_PX,
};
pub use ruler::{format_time, tick_step, ticks};
pub use waveform::{lighten, WaveformPalette, WAVEFORM_GAMMA};
pub(crate) use waveform::cached_mesh;

/// The ruler ends where the panel of the "View" group beside it starts.
const RULER_HEIGHT: f32 = crate::kit::GROUP_MARGIN + crate::kit::TITLE_H + crate::kit::TITLE_GAP;
/// The waveform runs beside that panel and the margin under it, less the point left to the separator line.
const DEFAULT_WAVEFORM_HEIGHT: f32 = crate::kit::PANEL_H + crate::kit::GROUP_MARGIN - 1.0;
/// How much lighter the odd measures' background is than the even ones'.
pub const MEASURE_BAND_LIGHTEN: f32 = 0.05;

/// A zoom button of the overview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoomStep {
    In,
    Out,
    Fit,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OverviewEvent {
    SeekRequested(f64),
    RegionChanged(Option<RegionSelection>),
    ViewportChanged { scroll_sec: f64, pixels_per_sec: f64 },
    Zoom(ZoomStep),
    SnapToggled(bool),
    NotesOnAllLanesToggled(bool),
    OnsetsToggled(bool),
}

pub struct OverviewOutput {
    pub events: Vec<OverviewEvent>,
    /// Where the strip (ruler and waveform, without the buttons) was drawn.
    pub strip: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OverviewStyle {
    /// Colours of the waveform and the background behind it: the application's global LUT.
    pub palette: WaveformPalette,
    pub ruler_background: Color32,
    pub ruler_text: Color32,
    pub tick: Color32,
    pub tick_minor: Color32,
    /// Odd measures are drawn with the palette's background lightened by this much (0..=1).
    pub measure_band_lighten: f32,
    pub region_fill: Color32,
    pub region_edge: Color32,
    pub viewport_fill: Color32,
    pub viewport_edge: Color32,
    pub playhead: Color32,
}

impl Default for OverviewStyle {
    fn default() -> Self {
        Self {
            palette: WaveformPalette::default(),
            ruler_background: crate::theme::WINDOW_BG,
            ruler_text: Color32::from_rgb(170, 178, 196),
            tick: Color32::from_rgb(120, 130, 152),
            tick_minor: Color32::from_rgb(64, 72, 90),
            measure_band_lighten: MEASURE_BAND_LIGHTEN,
            region_fill: Color32::from_rgba_premultiplied(133, 98, 32, 60),
            region_edge: Color32::from_rgb(255, 200, 90),
            viewport_fill: Color32::from_rgba_premultiplied(83, 83, 83, 22),
            viewport_edge: Color32::from_rgb(230, 235, 245),
            playhead: Color32::from_rgb(255, 90, 90),
        }
    }
}

/// `peaks(time_range, pixel_width)` returns exactly `pixel_width` columns of `(min, max, rms)`,
/// amplitudes in -1..1; it is called once per frame for the whole file.
pub struct OverviewTimeline<'a, P>
where
    P: Fn(Range<f64>, usize) -> Vec<(f32, f32, f32)>,
{
    audio_len_sec: f64,
    view: &'a TimelineView,
    main_width_px: f32,
    peaks: P,
    playhead_sec: f64,
    measure_starts: &'a [f64],
    snap_points: Option<&'a [f64]>,
    snapping: bool,
    lane_toggles: (bool, bool),
    looping: bool,
    gutter: f32,
    waveform_height: f32,
    style: OverviewStyle,
}

impl<'a, P> OverviewTimeline<'a, P>
where
    P: Fn(Range<f64>, usize) -> Vec<(f32, f32, f32)>,
{
    /// `main_width_px` is the width of the main view that `view` is shown in; it gives the length
    /// of the visible part.
    pub fn new(audio_len_sec: f64, view: &'a TimelineView, main_width_px: f32, peaks: P) -> Self {
        Self {
            audio_len_sec,
            view,
            main_width_px,
            peaks,
            playhead_sec: 0.0,
            measure_starts: &[],
            snap_points: None,
            snapping: true,
            lane_toggles: (false, false),
            looping: false,
            gutter: 0.0,
            waveform_height: DEFAULT_WAVEFORM_HEIGHT,
            style: OverviewStyle::default(),
        }
    }

    pub fn playhead(mut self, sec: f64) -> Self {
        self.playhead_sec = sec;
        self
    }

    /// Start of every measure: they give the alternating background bands, and the snap points
    /// unless `snap_points` is given.
    pub fn measure_starts(mut self, starts: &'a [f64]) -> Self {
        self.measure_starts = starts;
        self
    }

    /// Snap points other than the measure starts (for instance measures and beats).
    pub fn snap_points(mut self, points: &'a [f64]) -> Self {
        self.snap_points = Some(points);
        self
    }

    /// Current state of the magnet button (default: on).
    pub fn snapping(mut self, on: bool) -> Self {
        self.snapping = on;
        self
    }

    /// Current state of the "notes on all lanes" and "onsets" buttons.
    pub fn lane_toggles(mut self, notes_on_all: bool, onsets: bool) -> Self {
        self.lane_toggles = (notes_on_all, onsets);
        self
    }

    /// Current state of the loop button.
    pub fn looping(mut self, looping: bool) -> Self {
        self.looping = looping;
        self
    }

    /// Width of the column left of the strip (holding the zoom buttons); the strip starts right after it,
    /// so it can line up with the main view's timeline.
    pub fn gutter(mut self, width: f32) -> Self {
        self.gutter = width;
        self
    }

    pub fn waveform_height(mut self, height: f32) -> Self {
        self.waveform_height = height.max(8.0);
        self
    }

    pub fn style(mut self, style: OverviewStyle) -> Self {
        self.style = style;
        self
    }

    /// The waveform colours, normally `WaveformPalette::from_rgba(&lut.colors)` of the global LUT.
    pub fn palette(mut self, palette: WaveformPalette) -> Self {
        self.style.palette = palette;
        self
    }

    pub fn show(self, ui: &mut Ui, region: &mut Option<RegionSelection>) -> OverviewOutput {
        let mut events = Vec::new();
        let mut strip = Rect::NOTHING;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let size = vec2(self.gutter, RULER_HEIGHT + self.waveform_height);
            ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_min_size(size); // a child only keeps its content's size otherwise
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(crate::kit::GROUP_MARGIN);
                self.buttons(ui, &mut events);
            });
            let size = vec2(ui.available_width().max(1.0), RULER_HEIGHT + self.waveform_height);
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            strip = rect;
            if self.audio_len_sec > 0.0 && self.audio_len_sec.is_finite() {
                self.interact(ui, rect, region, &mut events);
                self.paint(ui, rect, *region);
            }
        });
        OverviewOutput { events, strip }
    }

    /// The zoom group (with the snap magnet) left of the strip.
    fn buttons(&self, ui: &mut Ui, events: &mut Vec<OverviewEvent>) {
        crate::kit::group(ui, "View", |ui| {
                    for (icon, tip, step) in [
                        ("zoom-in", "Zoom in", ZoomStep::In),
                        ("zoom-out", "Zoom out", ZoomStep::Out),
                        ("zoom-fit", "Zoom to fit", ZoomStep::Fit),
                    ] {
                        if crate::kit::ibtn(ui, icon, tip, false).clicked() {
                            events.push(OverviewEvent::Zoom(step));
                        }
                    }
                    crate::kit::sep(ui);
                    if crate::kit::ibtn(
                        ui,
                        "snap",
                        "Snap the seek point and the selection (hold Alt to invert)",
                        self.snapping,
                    )
                    .clicked()
                    {
                        events.push(OverviewEvent::SnapToggled(!self.snapping));
                    }
                    crate::kit::sep(ui);
                    let (notes, onsets) = self.lane_toggles;
                    if crate::kit::ibtn(ui, "layers", "Show notes on all lanes", notes).clicked() {
                        events.push(OverviewEvent::NotesOnAllLanesToggled(!notes));
                    }
                    if crate::kit::ibtn(ui, "onsets", "Show onsets", onsets).clicked() {
                        events.push(OverviewEvent::OnsetsToggled(!onsets));
                    }
        });
    }

    fn interact(
        &self,
        ui: &mut Ui,
        rect: Rect,
        region: &mut Option<RegionSelection>,
        events: &mut Vec<OverviewEvent>,
    ) {
        let ctx = ui.ctx().clone();
        let id = ui.scope_id().with("overview_strip");
        let drag_id = id.with("drag");
        let response = ui.interact(rect, id, Sense::click_and_drag());
        let map = OverviewMap { audio_len_sec: self.audio_len_sec, width_px: rect.width() };
        let vp_x = viewport_x(&map, viewport(self.view, self.main_width_px, self.audio_len_sec));
        let (shift, alt) = ui.input(|i| (i.modifiers.shift, i.modifiers.alt));
        let snap = if self.snapping != alt { self.snap_points.unwrap_or(self.measure_starts) } else { &[] };
        let wave_top = rect.top() + RULER_HEIGHT;
        let sec_at = |p: egui::Pos2| map.x_to_sec(p.x - rect.left());

        let mut state = ctx.data(|d| d.get_temp::<(DragState, PointerButton)>(drag_id));
        if response.drag_started() {
            let origin = ui.input(|i| i.pointer.press_origin()).or_else(|| response.interact_pointer_pos());
            state = origin.and_then(|origin| {
                let (x, in_wave) = (origin.x - rect.left(), origin.y >= wave_top);
                let (mode, button) = if response.drag_started_by(PointerButton::Primary) {
                    (hit_test_primary(x, &map, *region, vp_x, in_wave), PointerButton::Primary)
                } else if response.drag_started_by(PointerButton::Secondary) {
                    (hit_test_secondary(x, &map, *region, in_wave, shift), PointerButton::Secondary)
                } else {
                    return None;
                };
                Some((DragState { mode, origin_sec: sec_at(origin), region: *region, view: *self.view }, button))
            });
        }
        if let Some((drag, _)) = state.filter(|&(_, button)| crate::kit::drag_cancelled(&ctx, button)) {
            if *region != drag.region {
                *region = drag.region;
                events.push(OverviewEvent::RegionChanged(drag.region));
            }
            if *self.view != drag.view {
                events.push(OverviewEvent::ViewportChanged { scroll_sec: drag.view.scroll_sec, pixels_per_sec: drag.view.pixels_per_sec });
            }
            ctx.data_mut(|d| d.remove::<(DragState, PointerButton)>(drag_id));
            state = None;
        }
        if let (Some((drag, _)), true) = (state, response.dragged()) {
            if let Some(pointer) = ui.input(|i| i.pointer.latest_pos()) {
                let context = DragContext {
                    audio_len_sec: self.audio_len_sec,
                    main_width_px: self.main_width_px,
                    snap,
                };
                match drag_update(&drag, sec_at(pointer), &context) {
                    DragUpdate::Seek(sec) if (sec - self.playhead_sec).abs() > 1e-9 => {
                        events.push(OverviewEvent::SeekRequested(sec));
                    }
                    DragUpdate::Region(new) if *region != Some(new) => {
                        *region = Some(new);
                        events.push(OverviewEvent::RegionChanged(Some(new)));
                    }
                    DragUpdate::Viewport(new) if new != *self.view => {
                        events.push(OverviewEvent::ViewportChanged {
                            scroll_sec: new.scroll_sec,
                            pixels_per_sec: new.pixels_per_sec,
                        });
                    }
                    _ => {}
                }
            }
        }
        match state {
            Some(_) if response.drag_stopped() => {
                ctx.data_mut(|d| d.remove::<(DragState, PointerButton)>(drag_id));
            }
            Some(drag) => {
                ctx.data_mut(|d| d.insert_temp(drag_id, drag));
            }
            None => {}
        }

        let clicks = !crate::kit::clicks_swallowed(&ctx);
        if clicks && response.clicked_by(PointerButton::Primary) {
            if let Some(pos) = response.interact_pointer_pos() {
                events.push(OverviewEvent::SeekRequested(snap_to(sec_at(pos), snap)));
            }
        }
        if clicks && response.clicked_by(PointerButton::Secondary) && region.take().is_some() {
            events.push(OverviewEvent::RegionChanged(None));
        }

        let hover_mode = state.map(|(d, _)| d.mode).or_else(|| {
            let pos = response.hover_pos()?;
            let (x, in_wave) = (pos.x - rect.left(), pos.y >= wave_top);
            Some(match hit_test_secondary(x, &map, *region, in_wave, false) {
                handle @ (DragMode::RegionStart | DragMode::RegionEnd) => handle,
                _ => hit_test_primary(x, &map, *region, vp_x, in_wave),
            })
        });
        let icon = match hover_mode {
            Some(DragMode::CreateRegion) => CursorIcon::Crosshair,
            Some(
                DragMode::RegionStart | DragMode::RegionEnd | DragMode::ViewportLeft | DragMode::ViewportRight,
            ) => CursorIcon::ResizeHorizontal,
            Some(DragMode::MoveRegion | DragMode::PanViewport) => CursorIcon::Grab,
            Some(DragMode::Seek) | None => CursorIcon::Default,
        };
        if icon != CursorIcon::Default {
            ctx.set_cursor_icon(icon);
        }
    }

    fn paint(&self, ui: &Ui, rect: Rect, region: Option<RegionSelection>) {
        let style = &self.style;
        let ppp = ui.ctx().pixels_per_point();
        let painter = ui.painter_at(rect);
        let map = OverviewMap { audio_len_sec: self.audio_len_sec, width_px: rect.width() };
        let x_of = |sec: f64| rect.left() + map.sec_to_x(sec);
        let ruler = Rect::from_min_size(rect.min, vec2(rect.width(), RULER_HEIGHT));
        let wave = Rect::from_min_max(pos2(rect.left(), ruler.bottom()), rect.max);

        painter.rect_filled(ruler, 0.0, style.ruler_background);
        painter.rect_filled(wave, 0.0, style.palette.background());

        // background: every other measure slightly lighter, behind the waveform
        let band_color = lighten(style.palette.background(), style.measure_band_lighten);
        let pixel = |x: f32| (x * ppp).round() / ppp;
        let pps = f64::from(rect.width()) / self.audio_len_sec;
        for (start, end) in measure_bands(self.measure_starts, self.audio_len_sec, pps) {
            let band = Rect::from_min_max(pos2(pixel(x_of(start)), wave.top()), pos2(pixel(x_of(end)), wave.bottom()));
            painter.rect_filled(band, 0.0, band_color);
        }

        let columns = (wave.width() * ppp).round().max(1.0) as usize;
        let peaks = (self.peaks)(0.0..self.audio_len_sec, columns);
        let peaks = &peaks[..peaks.len().min(columns)];
        painter.add(waveform::cached_mesh(ui.ctx(), ui.scope_id().with("wave"), wave, ppp, peaks, &style.palette));

        self.ruler(&painter, ruler, &map, ppp);

        // the boxes stay below the ruler so the time labels remain readable
        if let Some(region) = region {
            let (left, right) = (x_of(region.start_sec), x_of(region.end_sec));
            painter.rect_filled(
                Rect::from_min_max(pos2(left, wave.top()), pos2(right.max(left + 1.0), wave.bottom())),
                0.0,
                style.region_fill,
            );
            let mut edges = LineBatch::new(ppp);
            for x in [left, right] {
                edges.solid(x, wave.top(), wave.bottom(), 2.0, style.region_edge);
            }
            painter.add(edges.into_shape());
            for x in [left, right] {
                painter.rect_filled(Rect::from_center_size(pos2(x, wave.center().y), vec2(6.0, 14.0)), 2.0, style.region_edge);
            }
        }

        let (vl, vr) = viewport_x(&map, viewport(self.view, self.main_width_px, self.audio_len_sec));
        let vp_rect = Rect::from_min_max(pos2(rect.left() + vl, wave.top()), pos2(rect.left() + vr, wave.bottom()));
        painter.rect_filled(vp_rect, 0.0, style.viewport_fill);
        painter.rect_stroke(vp_rect, 0.0, Stroke::new(1.0_f32, style.viewport_edge), StrokeKind::Inside);
        let mut handles = LineBatch::new(ppp);
        for x in [vp_rect.left() + 1.0, vp_rect.right() - 1.0] {
            handles.solid(x, wave.top(), wave.bottom(), 3.0, style.viewport_edge);
        }
        painter.add(handles.into_shape());

        let mut playhead = LineBatch::new(ppp);
        playhead.solid(x_of(self.playhead_sec.clamp(0.0, self.audio_len_sec)), rect.top(), rect.bottom(), 2.0, style.playhead);
        painter.add(playhead.into_shape());
    }

    fn ruler(&self, painter: &egui::Painter, ruler: Rect, map: &OverviewMap, ppp: f32) {
        let style = &self.style;
        let pps = f64::from(map.width_px) / self.audio_len_sec;
        let step = tick_step(pps, ruler::MIN_LABEL_SPACING_PX);
        let minor = ruler::minor_divisions(step, pps);
        let font = FontId::proportional(10.0);
        let (mut major_ticks, mut minor_ticks) = (LineBatch::new(ppp), LineBatch::new(ppp));
        for tick in ticks(self.audio_len_sec, step) {
            let x = ruler.left() + map.sec_to_x(tick);
            major_ticks.solid(x, ruler.bottom() - 7.0, ruler.bottom(), 1.0, style.tick);
            painter.text(pos2(x + 3.0, ruler.bottom() - 18.0), Align2::LEFT_TOP, format_time(tick), font.clone(), style.ruler_text);
            for k in 1..minor {
                let t = tick + step * f64::from(k) / f64::from(minor);
                if t < self.audio_len_sec {
                    let x = ruler.left() + map.sec_to_x(t);
                    minor_ticks.solid(x, ruler.bottom() - 3.0, ruler.bottom(), 1.0, style.tick_minor);
                }
            }
        }
        painter.add(minor_ticks.into_shape());
        painter.add(major_ticks.into_shape());
    }
}
