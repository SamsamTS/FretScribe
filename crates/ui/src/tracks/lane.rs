//! One lane: header, spectrogram strip, waveform strip and the offset drag.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use egui::{pos2, vec2, Color32, Context, Id, PointerButton, Rect, Response, Sense, Stroke, Ui, UiBuilder};
use fretscribe_analysis::Spectrogram;
use fretscribe_core::Track;

use super::events::TrackEvent;
use super::geometry::{clamp_rows, strip_pitch_px, BORDER_PX};
use super::header::{HeaderParams, TrackHeader};
use super::offset::{clamp_offset, drag_delta_sec, snap_offset, SNAP_TOLERANCE_PX};
use crate::spectro::{place_readout, white, HitZone, NoteLayer, NoteScene, Peak, SpectroCache, SpectroEvent, SpectroGeometry, SpectrogramView, WaveformView};
use crate::view::{PitchView, TimelineView, LANE_HEADER_WIDTH};

const BORDER_COLOR: Color32 = Color32::from_gray(60);
const GUIDE_SNAPPED: Color32 = Color32::from_rgb(245, 225, 60);
const NOTE_TICK: Color32 = Color32::from_rgb(130, 190, 255);
const ONSET_TICK: Color32 = Color32::from_rgb(255, 170, 90);
const FAINT_NOTES: f32 = 0.3;
const RESIZE_HANDLE_PT: f32 = 5.0;
const TICK_PT: f32 = 10.0;

/// What the lanes need from the audio side. Offsets are applied by the widgets, so everything here
/// is in the track's own audio time.
pub trait LaneSource {
    fn spectrogram(&self, track_id: u64) -> Option<&Spectrogram>;
    /// Bump when a spectrogram changes in place (streamed chunks).
    fn spectrogram_revision(&self, _track_id: u64) -> u64 {
        0
    }
    /// One `(min, max, rms)` per column over `audio_range_sec`.
    fn peaks(&self, track_id: u64, audio_range_sec: (f64, f64), columns: usize) -> Vec<Peak>;
    fn duration_sec(&self, track_id: u64) -> f64;
    fn onsets(&self, track_id: u64) -> &[f64];
    /// Offsets within `max_dist_sec` of `raw_offset_sec` that align the track's onsets with the
    /// beat lines or the reference track's onsets (backed by `analysis::sync::snap_offsets`).
    fn snap_candidates(&self, track_id: u64, raw_offset_sec: f64, max_dist_sec: f64) -> Vec<f64>;
}

/// Display preferences of the lanes, an app setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LaneOptions {
    pub show_notes_on_all: bool,
    pub show_onsets: bool,
    pub move_notes: bool,
}

impl Default for LaneOptions {
    fn default() -> Self {
        Self { show_notes_on_all: false, show_onsets: false, move_notes: true }
    }
}

#[derive(Default)]
pub struct LaneState {
    pub cache: SpectroCache,
}

/// The caller's lane inputs plus what `TrackLanes::show` derives from the frame; derefs to the inputs.
pub struct LaneShared<'a> {
    pub inputs: super::lanes::TrackLanes<'a>,
    pub view: TimelineView,
    pub pitch: PitchView,
    pub audible: &'a HashSet<u64>,
    /// Let ring tails of the project's notes, shared by the lanes that draw them.
    pub tails: &'a HashMap<u64, f64>,
}

impl<'a> std::ops::Deref for LaneShared<'a> {
    type Target = super::lanes::TrackLanes<'a>;
    fn deref(&self) -> &Self::Target {
        &self.inputs
    }
}

pub struct TrackLane<'a> {
    pub shared: &'a LaneShared<'a>,
    pub track: &'a Track,
    /// The whole lane, header column included.
    pub rect: Rect,
    pub shown_rows: u32,
    pub configured_rows: u32,
    /// The chord and key strip: with the spectrogram.
    pub chords_shown: bool,
}

/// What the note editor needs from the source lane's spectrogram.
#[derive(Clone, Debug)]
pub struct LanePointer {
    /// The part of the spectrogram not scrolled out of the lanes: raw pointer input counts only there.
    pub visible: Rect,
    pub geometry: SpectroGeometry,
    pub scene: Rc<NoteScene>,
    pub hovered_note: Option<(u64, HitZone)>,
    pub pitch_ruler: Rect,
}

pub struct LaneOutput {
    pub pointer: Option<LanePointer>,
    pub events: Vec<TrackEvent>,
    /// Only the source lane can draw (`Draw*`); on the other lanes a click only seeks.
    pub spectro: Vec<SpectroEvent>,
    pub notes: Option<NoteLayer>,
    pub grip: Response,
    /// New configured rows, and whether the height should animate to them (wheel) or follow at once (drag).
    pub resized_rows: Option<(u32, bool)>,
}

#[derive(Clone, Copy)]
struct OffsetDrag {
    start: f64,
    raw: f64,
    shown: f64,
    snapped: bool,
}

fn drag_key(track_id: u64) -> Id {
    crate::kit::uid(("offset-drag", track_id))
}

impl TrackLane<'_> {
    fn drive_drag(&self, ctx: &Context, response: &Response, move_notes: bool, events: &mut Vec<TrackEvent>) {
        let (id, key, pps) = (self.track.id, drag_key(self.track.id), self.shared.view.pixels_per_sec);
        if ctx.data(|d| d.get_temp::<OffsetDrag>(key)).is_some() && crate::kit::drag_cancelled(ctx, PointerButton::Primary) {
            ctx.data_mut(|d| d.remove::<OffsetDrag>(key));
            events.push(TrackEvent::OffsetDragCancelled);
            return;
        }
        if response.drag_started_by(PointerButton::Primary) {
            let o = self.track.offset_sec;
            ctx.data_mut(|d| d.insert_temp(key, OffsetDrag { start: o, raw: o, shown: o, snapped: false }));
            events.push(TrackEvent::OffsetDragBegan(id));
        }
        if response.dragged_by(PointerButton::Primary) {
            if let Some(mut drag) = ctx.data(|d| d.get_temp::<OffsetDrag>(key)) {
                let (alt, fine) = ctx.input(|i| (i.modifiers.alt, i.modifiers.shift));
                drag.raw = clamp_offset(drag.raw + drag_delta_sec(response.drag_delta().x, pps, fine));
                let candidates = if alt { Vec::new() } else { self.shared.source.snap_candidates(id, drag.raw, SNAP_TOLERANCE_PX / pps) };
                let (shown, snapped) = snap_offset(drag.raw, &candidates, pps);
                (drag.shown, drag.snapped) = (clamp_offset(shown), snapped);
                ctx.data_mut(|d| d.insert_temp(key, drag));
                events.push(TrackEvent::OffsetChanged { id, offset_sec: drag.shown, move_notes });
            }
        }
        if response.drag_stopped() && ctx.data(|d| d.get_temp::<OffsetDrag>(key)).is_some() {
            ctx.data_mut(|d| d.remove::<OffsetDrag>(key));
            events.push(TrackEvent::OffsetDragEnded(id));
        }
    }

    pub fn show(self, ui: &mut Ui, state: &mut LaneState, options: &mut LaneOptions) -> LaneOutput {
        let ctx = ui.ctx().clone();
        let (shared, track) = (self.shared, self.track);
        let id = track.id;
        let ppp = ctx.pixels_per_point();
        let px = |n: u32| n as f32 / ppp;
        let pitch_px = strip_pitch_px(ppp);
        let wave_h = px(pitch_px - BORDER_PX);
        let is_source = shared.project.source_track == id;
        let (view, rect) = (shared.view, self.rect);
        let timeline_left = rect.left() + LANE_HEADER_WIDTH;
        let spec_rect = Rect::from_min_size(pos2(timeline_left, rect.top()), vec2(rect.right() - timeline_left, px(self.shown_rows * pitch_px)));
        let chord_rect = Rect::from_min_size(pos2(timeline_left, spec_rect.bottom()), vec2(spec_rect.width(), if is_source && self.chords_shown { px(pitch_px) } else { 0.0 }));
        let wave_rect = Rect::from_min_size(pos2(timeline_left, chord_rect.bottom()), vec2(spec_rect.width(), px(pitch_px)));
        let mut events = Vec::new();

        // Raw pointer reads must ignore what the lanes' scroll area hides under the header and the sheet.
        let clip = ui.clip_rect();
        let mut areas = vec![wave_rect, chord_rect];
        if (!is_source || shared.notes_hidden) && self.shown_rows > 0 {
            areas.push(spec_rect);
        }
        areas.iter_mut().for_each(|r| *r = r.intersect(clip));
        let input = super::region::RegionInput { region: shared.region, audio_len_sec: shared.audio_len_sec, snap: shared.region_snap, snapping: shared.region_snapping };
        if let Some(change) = super::region::drive(&ctx, ui.scope_id().with(("region", id)), &areas, timeline_left, &view, &input) {
            events.push(TrackEvent::RegionChanged(change));
        }

        let move_notes = is_source && options.move_notes;
        let wave_response = ui.interact(wave_rect, ui.scope_id().with(("wave", id)), Sense::click_and_drag());
        self.drive_drag(&ctx, &wave_response, move_notes, &mut events);
        if let Some(p) = crate::kit::click_pos(&wave_response) {
            events.push(TrackEvent::SeekRequested(view.x_to_sec(p.x - timeline_left)));
        }

        let header = TrackHeader::show(
            ui,
            Rect::from_min_size(rect.min, vec2(LANE_HEADER_WIDTH, rect.height())),
            HeaderParams {
                track,
                offset_sec: ctx.data(|d| d.get_temp::<OffsetDrag>(drag_key(id))).map_or(track.offset_sec, |d| d.shown),
                is_source,
                is_reference: shared.reference_track == id,
                audible: shared.audible.contains(&id),
                can_remove: shared.project.tracks.len() > 1,
                move_notes: &mut options.move_notes,
                // A collapsed lane has no room for the whole grid.
                tools: shared.tools.filter(|_| is_source && self.shown_rows > 0),
                sync: shared.sync.iter().find(|v| v.track == id),
            },
        );
        events.extend(header.events);
        self.drive_drag(&ctx, &header.offset_handle, move_notes, &mut events);

        let drag = ctx.data(|d| d.get_temp::<OffsetDrag>(drag_key(id)));
        let offset = drag.map_or(track.offset_sec, |d| d.shown);
        let mut spectro_events = Vec::new();
        let mut pointer = None;
        let mut resized_rows = None;
        let mut notes = None;

        if self.shown_rows > 0 {
            let height = spec_rect.height() - px(BORDER_PX);
            let mut sui = ui.new_child(UiBuilder::new().max_rect(spec_rect));
            sui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let pitch = shared.pitch;
            match shared.source.spectrogram(id) {
                Some(spectrogram) => {
                    let notes_here = (is_source || options.show_notes_on_all) && !shared.notes_hidden;
                    let mut widget = SpectrogramView::new(spectrogram, shared.style, shared.project.pitch_ref(), &shared.project.tuning)
                        .capo(shared.project.capo)
                        .audio_offset(offset)
                        .revision(shared.source.spectrogram_revision(id))
                        .focus(shared.focus)
                        .region(shared.region.map(|r| (r.start_sec, r.end_sec)))
                        .height(height);
                    if notes_here {
                        widget = widget.ring_tails(shared.tails).notes(&shared.project.notes, shared.times, if is_source { shared.selected } else { &[] });
                        if is_source {
                            widget = widget.highlighted(shared.highlighted);
                        }
                    }
                    let copies: Vec<u64> = shared.project.measures.iter().filter(|m| m.repeat_of.is_some()).map(|m| m.id).collect();
                    if !copies.is_empty() {
                        widget = widget.dimmed(shared.project.notes.iter().filter(|n| copies.contains(&n.start.measure)).map(|n| n.id).collect());
                    }
                    widget = widget.quiet(shared.measures_edited).info(shared.info);
                    if is_source {
                        widget = widget.ghost(shared.ghost.filter(|_| !shared.notes_hidden));
                    } else {
                        widget = widget.note_opacity(FAINT_NOTES);
                    }
                    let out = widget.show(&mut sui, &view, &pitch, &mut state.cache);
                    notes = Some(out.notes);
                    if is_source {
                        pointer =
                            Some(LanePointer { visible: out.geometry.rect.intersect(clip), geometry: out.geometry, scene: out.scene, hovered_note: out.hovered_note, pitch_ruler: out.pitch_ruler });
                    }
                    spectro_events.extend(out.events.into_iter().filter(|e| is_source || matches!(e, SpectroEvent::SeekRequested(_))));
                }
                None => {
                    ui.painter_at(spec_rect).rect_filled(spec_rect, 0.0, Color32::from_gray(12));
                }
            }
            let painter = ui.painter_at(spec_rect);
            painter.rect_filled(Rect::from_min_max(pos2(spec_rect.left(), spec_rect.bottom() - px(BORDER_PX)), spec_rect.max), 0.0, BORDER_COLOR);
        }

        if self.shown_rows > 0 && shared.wheel_rows != 0.0 && ctx.pointer_hover_pos().is_some_and(|p| rect.intersect(clip).contains(p)) {
            resized_rows = Some((clamp_rows(i64::from(self.configured_rows) + shared.wheel_rows as i64), true));
        }

        if self.shown_rows > 0 && self.shown_rows == self.configured_rows {
            let key = crate::kit::uid(("resize-drag", id));
            if let Some((start, _)) = ctx.data(|d| d.get_temp::<(u32, f32)>(key)).filter(|_| crate::kit::drag_cancelled(&ctx, PointerButton::Primary)) {
                ctx.data_mut(|d| d.remove::<(u32, f32)>(key));
                resized_rows = Some((start, false));
            }
            // The bottom edge of the waveform and, in the header column, of the lane.
            for (tag, left, right, bottom) in [("resize", wave_rect.left(), wave_rect.right(), wave_rect.bottom()), ("resize-header", rect.left(), timeline_left, rect.bottom())] {
                let handle = Rect::from_min_max(pos2(left, bottom - RESIZE_HANDLE_PT), pos2(right, bottom));
                let response = ui.interact(handle, ui.scope_id().with((tag, id)), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeVertical);
                if response.drag_started() {
                    ctx.data_mut(|d| d.insert_temp(key, (self.configured_rows, 0.0_f32)));
                }
                if response.drag_stopped() {
                    ctx.data_mut(|d| d.remove::<(u32, f32)>(key));
                }
                if let (true, Some((start, acc))) = (response.dragged(), ctx.data(|d| d.get_temp::<(u32, f32)>(key))) {
                    let acc = acc + response.drag_delta().y;
                    ctx.data_mut(|d| d.insert_temp(key, (start, acc)));
                    resized_rows = Some((clamp_rows(i64::from(start) + (acc * ppp / pitch_px as f32).round() as i64), false));
                }
            }
        }

        let palette = crate::overview::WaveformPalette::from_rgba(&shared.style.lut.colors);
        if is_source && self.chords_shown {
            let half = px((pitch_px - BORDER_PX) / 2);
            let empty = super::LaneHarmony::default();
            let harmony = shared.harmony.unwrap_or(&empty);
            let strip = super::harmony::Strip { view: &view, offset, palette: &palette, locked: shared.measures_edited };
            for (keys, units, top) in [(false, &harmony.chords, 0.0), (true, &harmony.keys, half)] {
                let rect = Rect::from_min_size(pos2(chord_rect.left(), chord_rect.top() + top), vec2(chord_rect.width(), half));
                super::harmony::row(ui, rect, &strip, units, keys, &mut events);
            }
            let painter = ui.painter_at(chord_rect);
            if let Some(r) = shared.region {
                crate::spectro::paint_region(&painter, chord_rect, &view, r.start_sec, r.end_sec);
            }
            painter.hline(chord_rect.x_range(), chord_rect.top() + half, Stroke::new(1.0_f32, BORDER_COLOR));
            painter.rect_filled(Rect::from_min_max(pos2(chord_rect.left(), chord_rect.bottom() - px(BORDER_PX)), chord_rect.max), 0.0, BORDER_COLOR);
        }
        let wave = WaveformView::new(wave_h).palette(&palette).audio_offset(offset).cache(ui.scope_id().with(("wave", id)));
        wave.paint(ui, Rect::from_min_size(wave_rect.min, vec2(wave_rect.width(), wave_h)), &view, |range, n| shared.source.peaks(id, range, n));
        let painter = ui.painter_at(wave_rect);
        if let Some(r) = shared.region {
            crate::spectro::paint_region(&painter, wave_rect, &view, r.start_sec, r.end_sec);
        }
        painter.rect_filled(Rect::from_min_max(pos2(wave_rect.left(), wave_rect.bottom() - px(BORDER_PX)), wave_rect.max), 0.0, BORDER_COLOR);
        if let Some(change) = super::region::handles(ui, ui.scope_id().with(("region-handles", id)), wave_rect.intersect(clip), timeline_left, &view, &input) {
            events.push(TrackEvent::RegionChanged(change));
        }

        let x_of = |sec: f64| timeline_left + view.sec_to_x(sec);
        let visible = view.visible_range(wave_rect.width());
        if self.shown_rows == 0 && is_source && !shared.notes_hidden {
            for note in &shared.project.notes {
                if let Some(start) = shared.times.start_sec(note.id).filter(|s| visible.contains(s)) {
                    painter.vline(x_of(start), wave_rect.top()..=wave_rect.top() + TICK_PT, Stroke::new(1.5_f32, NOTE_TICK));
                }
            }
        }
        if options.show_onsets {
            let onsets = shared.source.onsets(id);
            let (lo, hi) = (onsets.partition_point(|o| o + offset < visible.start), onsets.partition_point(|o| o + offset <= visible.end));
            for &onset in &onsets[lo..hi] {
                painter.vline(x_of(onset + offset), wave_rect.bottom() - TICK_PT..=wave_rect.bottom(), Stroke::new(1.0_f32, ONSET_TICK));
            }
        }
        ui.painter_at(rect).vline(timeline_left, rect.y_range(), Stroke::new(1.0_f32, BORDER_COLOR));

        if let Some(drag) = drag {
            let lane_painter = ui.painter_at(Rect::from_min_max(pos2(timeline_left, rect.top()), rect.max));
            let duration = shared.source.duration_sec(id);
            let outline = Rect::from_min_max(pos2(x_of(drag.start), rect.top()), pos2(x_of(drag.start + duration), wave_rect.bottom()));
            lane_painter.rect_stroke(outline, 0.0, Stroke::new(1.0_f32, white(120)), egui::StrokeKind::Inside);
            lane_painter.vline(x_of(offset), rect.y_range(), Stroke::new(1.5_f32, if drag.snapped { GUIDE_SNAPPED } else { white(200) }));
            if let Some(pointer) = ctx.pointer_latest_pos() {
                let galley = lane_painter.layout_no_wrap(super::offset::format_offset(offset), egui::FontId::monospace(12.0), Color32::WHITE);
                let size = galley.size() + vec2(10.0, 6.0);
                let at = place_readout(wave_rect, pointer, size);
                lane_painter.rect_filled(Rect::from_min_size(at, size), 3.0, Color32::from_black_alpha(210));
                lane_painter.galley(at + vec2(5.0, 3.0), galley, Color32::WHITE);
            }
        }

        LaneOutput { pointer, events, spectro: spectro_events, notes, grip: header.grip, resized_rows }
    }
}
