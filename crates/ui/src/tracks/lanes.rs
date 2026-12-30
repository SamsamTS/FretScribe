//! The stack of lanes inside the scrolling lane area.

use std::collections::{HashMap, HashSet};

use egui::{pos2, vec2, Context, CornerRadius, FontId, Id, Rect, Sense, Stroke, Ui, UiBuilder};
use fretscribe_core::{audible_tracks, ring::ring_end_secs, NoteTimes, Project};

use super::events::TrackEvent;
use super::geometry::{self, LaneStrip, COLLAPSE_ANIM_SEC, REORDER_TAU_MS, RESIZE_TAU_MS, SPECTRO_ROWS};
use super::header::SyncView;
use super::lane::{LaneOptions, LanePointer, LaneShared, LaneSource, LaneState, TrackLane};
use crate::nav::maths::smooth;
use crate::note_editor::ActionButton;
use crate::spectro::{white, GhostShape, NoteLayer, SpectroEvent, SpectroStyle};
use crate::view::RegionSelection;
use crate::view::{PitchView, TimelineView, LANE_HEADER_WIDTH};

pub fn audible_set(project: &Project) -> HashSet<u64> {
    audible_tracks(project).into_iter().collect()
}

/// Exponential approach to `target`, advanced once per egui pass however often it is called.
fn glide(ctx: &Context, key: Id, target: f32, tau_ms: f64) -> f32 {
    let pass = ctx.cumulative_pass_nr();
    let (mut value, last) = ctx.data(|d| d.get_temp::<(f32, u64)>(key)).unwrap_or((target, pass));
    if pass != last {
        let dt = f64::from(ctx.input(|i| i.stable_dt)).min(0.05);
        value = smooth(f64::from(value), f64::from(target), dt, tau_ms) as f32;
    }
    if (value - target).abs() < 0.01 {
        value = target;
    } else {
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(key, (value, pass)));
    value
}

/// Owned by the app, next to the project: configured heights and per-lane caches.
#[derive(Default)]
pub struct TrackLanesState {
    rows: HashMap<u64, u32>,
    smooth_rows: HashSet<u64>,
    lanes: HashMap<u64, LaneState>,
    order: Vec<u64>,
    tops_px: HashMap<u64, f32>,
    pub(super) slide_px: HashMap<u64, f32>,
}

impl TrackLanesState {
    /// Strips as they are this frame (collapse animation included) and the content height with the
    /// "+" row. Cheap and idempotent, so the app can call it before `show` to feed the navigation.
    pub fn strips(&self, ctx: &Context, project: &Project) -> (Vec<LaneStrip>, u32) {
        let lanes: Vec<(u64, u32)> = project
            .tracks
            .iter()
            .map(|t| {
                let tau = if self.smooth_rows.contains(&t.id) { RESIZE_TAU_MS } else { 0.0 };
                let rows = glide(ctx, crate::kit::uid(("rows", t.id)), self.configured_rows(t.id) as f32, tau);
                let open = ctx.animate_bool_with_time(crate::kit::uid(("collapse", t.id)), !t.spectrogram_collapsed, COLLAPSE_ANIM_SEC);
                // The source lane has one more strip, for chords and keys, that goes with the spectrogram.
                let shown = geometry::rows_shown(rows, open);
                (t.id, shown + u32::from(t.id == project.source_track && shown > 0))
            })
            .collect();
        geometry::stack(&lanes, geometry::strip_pitch_px(ctx.pixels_per_point()))
    }

    /// When the track order changes, lanes start from where they were and glide to their new place.
    fn slide(&mut self, ctx: &Context, project: &Project, strips: &[LaneStrip]) {
        let order: Vec<u64> = project.tracks.iter().map(|t| t.id).collect();
        if order != self.order {
            for s in strips {
                if let Some(old) = self.tops_px.get(&s.id) {
                    *self.slide_px.entry(s.id).or_default() += old - s.top_px as f32;
                }
            }
            self.order = order;
        }
        self.tops_px = strips.iter().map(|s| (s.id, s.top_px as f32)).collect();
        let dt = f64::from(ctx.input(|i| i.stable_dt)).min(0.05);
        self.slide_px.retain(|_, off| {
            *off = smooth(f64::from(*off), 0.0, dt, REORDER_TAU_MS) as f32;
            off.abs() >= 0.5
        });
        if !self.slide_px.is_empty() {
            ctx.request_repaint();
        }
    }

    /// Rows set per track, sorted by id, for saving.
    pub fn saved_rows(&self) -> Vec<(u64, u32)> {
        let mut rows: Vec<_> = self.rows.iter().map(|(id, n)| (*id, *n)).collect();
        rows.sort_unstable();
        rows
    }

    pub fn restore_rows(&mut self, rows: &[(u64, u32)]) {
        self.rows = rows.iter().map(|(id, n)| (*id, geometry::clamp_rows(i64::from(*n)))).collect();
    }

    pub fn configured_rows(&self, track_id: u64) -> u32 {
        self.rows.get(&track_id).copied().unwrap_or(SPECTRO_ROWS)
    }
}

pub struct TrackLanes<'a> {
    pub project: &'a Project,
    pub source: &'a dyn LaneSource,
    pub style: &'a SpectroStyle,
    pub times: &'a NoteTimes,
    pub selected: &'a [u64],
    /// Source-lane notes drawn as hovered (those under the marquee).
    pub highlighted: &'a [u64],
    pub ghost: Option<&'a GhostShape>,
    /// Lines under the hover readout (see `SpectrogramView::info`).
    pub info: &'a [(String, egui::Color32)],
    pub reference_track: u64,
    /// Tracks being aligned or with alignment candidates.
    pub sync: &'a [SyncView],
    /// Guitar focus range and strength, see `SpectrogramView::focus`.
    pub focus: Option<(f32, f32, f32)>,
    /// The tool grid of the source track's header.
    pub tools: Option<&'a [ActionButton]>,
    /// Chords and keys of the source track, once analysed.
    pub harmony: Option<&'a super::LaneHarmony>,
    /// Edit measures mode: chords, keys and notes are shown but cannot be edited (no hover either).
    pub measures_edited: bool,
    /// The region selection (drawn on every lane, edited by right-drag), its snap points and the audio length.
    pub region: Option<RegionSelection>,
    pub region_snap: &'a [f64],
    pub region_snapping: bool,
    pub audio_len_sec: f64,
    /// Alt is held with no note gesture under way: no notes or ghost are drawn, and a right-drag on the
    /// source spectrogram edits the region instead of selecting.
    pub notes_hidden: bool,
    /// Only the synth is heard: no lane is audible.
    pub synth_solo: bool,
    /// Alt + wheel notches read by the nav this frame (`ViewController::wheel_rows`).
    pub wheel_rows: f64,
    /// The header toggles change them: see `TrackLanesOutput::options`.
    pub options: LaneOptions,
}

pub struct TrackLanesOutput {
    /// The source lane's geometry and hover, when its spectrogram is shown.
    pub source_pointer: Option<LanePointer>,
    pub options: LaneOptions,
    pub events: Vec<TrackEvent>,
    /// Note and seek requests from the spectrograms, with the lane they came from.
    pub spectro: Vec<(u64, SpectroEvent)>,
    /// To paint above the grid and bar lines.
    pub notes: Vec<NoteLayer>,
}

impl TrackLanes<'_> {
    /// `lanes` is the scrolling area, header column included; the timeline starts `LANE_HEADER_WIDTH`
    /// to its right. `scroll_y_pt` is `ViewController::offset_y`.
    pub fn show(self, ui: &mut Ui, lanes: Rect, view: &TimelineView, pitch: &PitchView, scroll_y_pt: f32, state: &mut TrackLanesState) -> TrackLanesOutput {
        let ctx = ui.ctx().clone();
        let ppp = ctx.pixels_per_point();
        let (strips, content_px) = state.strips(&ctx, self.project);
        let audible = if self.synth_solo { HashSet::new() } else { audible_set(self.project) };
        let mut options = self.options;
        state.slide(&ctx, self.project, &strips);
        state.lanes.retain(|id, _| self.project.tracks.iter().any(|t| t.id == *id));
        let notes_shown = !self.notes_hidden && strips.iter().any(|s| s.rows > 0);
        let tails = if notes_shown { ring_end_secs(self.project) } else { HashMap::new() };
        let (project, shared) = (self.project, LaneShared { inputs: self, view: *view, pitch: *pitch, audible: &audible, tails: &tails });
        let mut area = ui.new_child(UiBuilder::new().max_rect(lanes));
        area.set_clip_rect(lanes.intersect(ui.clip_rect()));
        area.painter().rect_filled(lanes, 0.0, crate::theme::TITLE_BG);
        let (mut events, mut spectro, mut notes) = (Vec::new(), Vec::new(), Vec::new());
        let mut source_pointer = None;
        let mut rects = Vec::new();
        let mut grip_drag: Option<(usize, egui::Response)> = None;

        for (index, (track, strip)) in project.tracks.iter().zip(&strips).enumerate() {
            let rect = Rect::from_min_size(
                pos2(lanes.left(), lanes.top() - scroll_y_pt + (strip.top_px as f32 + state.slide_px.get(&track.id).copied().unwrap_or(0.0)) / ppp),
                vec2(lanes.width(), strip.height_px() as f32 / ppp),
            );
            rects.push(rect);
            if !rect.intersects(lanes) {
                continue;
            }
            let configured = state.configured_rows(track.id);
            let lane_state = state.lanes.entry(track.id).or_default();
            let out = TrackLane {
                shared: &shared,
                track,
                rect,
                shown_rows: strip.rows.saturating_sub(u32::from(track.id == project.source_track && strip.rows > 0)),
                configured_rows: configured,
                chords_shown: strip.rows > 0,
            }
            .show(&mut area, lane_state, &mut options);
            events.extend(out.events);
            source_pointer = source_pointer.or(out.pointer);
            spectro.extend(out.spectro.into_iter().map(|e| (track.id, e)));
            notes.extend(out.notes);
            if let Some((rows, smooth)) = out.resized_rows {
                state.rows.insert(track.id, rows);
                if smooth {
                    state.smooth_rows.insert(track.id);
                } else {
                    state.smooth_rows.remove(&track.id);
                }
            }
            if (out.grip.dragged() || out.grip.drag_stopped()) && !crate::kit::drag_cancelled(&ctx, egui::PointerButton::Primary) {
                grip_drag = Some((index, out.grip));
            }
        }

        let pitch_px = geometry::strip_pitch_px(ppp);
        let plus = Rect::from_min_size(pos2(lanes.left(), lanes.top() - scroll_y_pt + (content_px - pitch_px) as f32 / ppp), vec2(lanes.width(), pitch_px as f32 / ppp));
        if plus.intersects(lanes) {
            // A button inside the header column (never wider than it), in the row below the last track.
            let button = Rect::from_center_size(pos2(lanes.left() + LANE_HEADER_WIDTH / 2.0, plus.center().y), vec2(LANE_HEADER_WIDTH - 16.0, 32.0));
            let response = area.interact(button, area.scope_id().with("add-track"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            area.painter().rect(
                button,
                CornerRadius::same(crate::theme::CONTROL_RADIUS),
                if response.hovered() { crate::theme::BORDER } else { crate::theme::PANEL_BG },
                Stroke::new(1.0_f32, crate::theme::BORDER),
                egui::StrokeKind::Inside,
            );
            let galley = area.painter().layout_no_wrap("Add track".to_owned(), FontId::proportional(13.0), crate::theme::TEXT);
            let (icon, gap) = (18.0, 8.0);
            let x = button.center().x - (icon + gap + galley.size().x) / 2.0;
            crate::kit::icon_at(&area, "add-track", Rect::from_min_size(pos2(x, button.center().y - icon / 2.0), vec2(icon, icon)), icon);
            area.painter().galley(pos2(x + icon + gap, button.center().y - galley.size().y / 2.0), galley, crate::theme::TEXT);
            if response.clicked() {
                events.push(TrackEvent::AddTrackRequested);
            }
        }

        if let (Some((index, grip)), Some(pointer)) = (grip_drag, ctx.pointer_latest_pos()) {
            let centers: Vec<f32> = rects.iter().map(|r| r.center().y).collect();
            let target = geometry::reorder_index(&centers, index, pointer.y);
            let others: Vec<&Rect> = rects.iter().enumerate().filter(|&(i, _)| i != index).map(|(_, r)| r).collect();
            let y = others.get(target).map_or_else(|| others.last().map_or(lanes.top(), |r| r.bottom()), |r| r.top());
            area.painter_at(lanes).hline(lanes.x_range(), y, Stroke::new(2.0_f32, white(220)));
            if grip.drag_stopped() && target != index {
                events.push(TrackEvent::ReorderRequested { id: project.tracks[index].id, new_index: target });
            }
        }
        TrackLanesOutput { source_pointer, options, events, spectro, notes }
    }
}
