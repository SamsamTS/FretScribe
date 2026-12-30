use egui::{CentralPanel, Context, Event, PointerButton, Pos2, RawInput, Rect};
use fretscribe_analysis::{Levels, Lut, Spectrogram};
use fretscribe_core::{NoteTimes, Project};
use std::collections::HashSet;
use std::sync::Arc;

use super::*;
use crate::note_editor::{header_tools, ActionButton};
use crate::spectro::SpectroStyle;
use crate::view::{PitchView, TimelineView, LANE_HEADER_WIDTH};

const PITCH: u32 = 67;

fn project() -> Project {
    fretscribe_core::testkit::band(20.0)
}

#[test]
fn display_follows_core_audibility() {
    let mut p = project();
    assert_eq!(audible_set(&p), HashSet::from([1, 2, 3]));
    p.tracks[1].muted = true;
    assert_eq!(audible_set(&p), HashSet::from([1, 3]));
    p.tracks[2].solo = true;
    assert_eq!(audible_set(&p), HashSet::from([3]));
    p.tracks[1].muted = false;
    p.tracks[1].solo = true;
    p.tracks[2].muted = true;
    assert_eq!(audible_set(&p), HashSet::from([2, 3]), "solo wins over mute");
    assert!(opacity_for(true) > opacity_for(false));
}

struct Silent;

impl LaneSource for Silent {
    fn spectrogram(&self, _: u64) -> Option<&Spectrogram> {
        None
    }
    fn peaks(&self, _: u64, _: (f64, f64), columns: usize) -> Vec<crate::spectro::Peak> {
        vec![(-0.5, 0.5, 0.2); columns]
    }
    fn duration_sec(&self, _: u64) -> f64 {
        20.0
    }
    fn onsets(&self, _: u64) -> &[f64] {
        &[]
    }
    fn snap_candidates(&self, _: u64, _: f64, _: f64) -> Vec<f64> {
        Vec::new()
    }
}

struct Harness {
    ctx: Context,
    project: Project,
    state: TrackLanesState,
    time: f64,
    rows: f64,
    bottom: f32,
    tools: Option<Vec<ActionButton>>,
    region: Option<crate::view::RegionSelection>,
    snap: Vec<f64>,
    snapping: bool,
    mods: egui::Modifiers,
    hidden: bool,
}

impl Harness {
    fn new() -> Self {
        let mut h = Self {
            ctx: Context::default(),
            project: project(),
            state: TrackLanesState::default(),
            time: 0.0,
            rows: 0.0,
            bottom: 700.0,
            tools: None,
            region: None,
            snap: Vec::new(),
            snapping: false,
            mods: Default::default(),
            hidden: false,
        };
        h.frame(Vec::new());
        h
    }

    fn frame(&mut self, events: Vec<Event>) -> Vec<TrackEvent> {
        self.time += 0.05;
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1000.0, 700.0))),
            time: Some(self.time),
            events: [Event::ModifiersChanged(self.mods)].into_iter().chain(events).collect(),
            ..Default::default()
        };
        let style = SpectroStyle { levels: Levels::default(), gamma: 1.0, lut: Arc::new(Lut::builtin()) };
        let times = NoteTimes::default();
        let (rows, bottom) = (std::mem::take(&mut self.rows), self.bottom);
        let mut out = Vec::new();
        let _ = self.ctx.run_ui(raw, |ui| {
            CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
                let lanes = Rect::from_min_size(Pos2::ZERO, egui::vec2(1000.0, bottom));
                let o = TrackLanes {
                    project: &self.project,
                    source: &Silent,
                    style: &style,
                    times: &times,
                    selected: &[],
                    highlighted: &[],
                    ghost: None,
                    info: &[],
                    reference_track: 1,
                    sync: &[],
                    focus: None,
                    tools: self.tools.as_deref(),
                    harmony: None,
                    measures_edited: false,
                    region: self.region,
                    region_snap: &self.snap,
                    region_snapping: self.snapping,
                    audio_len_sec: 20.0,
                    notes_hidden: self.hidden,
                    synth_solo: false,
                    wheel_rows: rows,
                    options: Default::default(),
                }
                .show(ui, lanes, &TimelineView::new(0.0, 100.0), &PitchView::default(), 0.0, &mut self.state);
                out = o.events;
            });
        });
        if let Some(TrackEvent::RegionChanged(r)) = out.iter().rev().find(|e| matches!(e, TrackEvent::RegionChanged(_))) {
            self.region = *r;
        }
        out
    }

    fn click(&mut self, pos: Pos2) -> Vec<TrackEvent> {
        let button = |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)])
    }
}

fn lane_top(h: &Harness, index: usize) -> f32 {
    let (strips, _) = h.state.strips(&h.ctx, &h.project);
    strips[index].top_px as f32 / h.ctx.pixels_per_point()
}

#[test]
fn mute_button_and_add_row_emit_events() {
    let mut h = Harness::new();
    let top = lane_top(&h, 1);
    let mute = Pos2::new(4.0 + 3.0 + 18.0 + 13.0, top + 2.0 + 30.0 + 15.0);
    assert_eq!(h.click(mute), vec![TrackEvent::MuteToggled(2)]);
    for t in &mut h.project.tracks {
        t.spectrogram_collapsed = true;
    }
    for _ in 0..30 {
        h.frame(Vec::new());
    }
    let (_, content) = h.state.strips(&h.ctx, &h.project);
    // The button sits in the middle of the last row, inside the header column.
    let row_middle = (content - PITCH) as f32 + PITCH as f32 / 2.0;
    assert!(h.click(Pos2::new(100.0, row_middle)).contains(&TrackEvent::AddTrackRequested));
    assert!(!h.click(Pos2::new(LANE_HEADER_WIDTH + 100.0, row_middle)).contains(&TrackEvent::AddTrackRequested), "only the button adds a track, not the whole row");
}

#[test]
fn collapsing_shrinks_the_lane_in_whole_rows() {
    let mut h = Harness::new();
    let (before, _) = h.state.strips(&h.ctx, &h.project);
    // The source lane has one more strip, for chords and keys.
    assert_eq!((before[0].rows, before[1].rows), (SPECTRO_ROWS + 1, SPECTRO_ROWS));
    h.project.tracks[0].spectrogram_collapsed = true;
    let mut seen = Vec::new();
    for _ in 0..30 {
        h.frame(Vec::new());
        seen.push(h.state.strips(&h.ctx, &h.project).0[0].rows);
    }
    assert!(seen.windows(2).all(|w| w[0] >= w[1]));
    assert_eq!(*seen.last().unwrap(), 0, "the chord strip goes with the spectrogram");
    let (after, content) = h.state.strips(&h.ctx, &h.project);
    assert_eq!(after[1].top_px, PITCH);
    assert!(after.iter().all(|s| s.top_px % PITCH == 0) && content % PITCH == 0);
}

#[test]
fn one_alt_wheel_notch_from_the_nav_resizes_the_lane_by_a_row_with_animation() {
    let mut h = Harness::new();
    let pos = Pos2::new(500.0, 100.0);
    h.frame(vec![Event::PointerMoved(pos)]);
    h.rows = 1.0;
    h.frame(Vec::new());
    assert_eq!(h.state.configured_rows(1), SPECTRO_ROWS + 1);
    let mut seen = vec![h.state.strips(&h.ctx, &h.project).0[0].rows];
    for _ in 0..30 {
        h.frame(Vec::new());
        seen.push(h.state.strips(&h.ctx, &h.project).0[0].rows);
    }
    assert!(seen.windows(2).all(|w| w[0] <= w[1]) && *seen.last().unwrap() == SPECTRO_ROWS + 2, "{seen:?}");
    h.rows = -1.0;
    h.frame(Vec::new());
    assert_eq!(h.state.configured_rows(1), SPECTRO_ROWS);
}

#[test]
fn reordering_slides_lanes_to_their_new_place() {
    let mut h = Harness::new();
    let first_top = h.state.strips(&h.ctx, &h.project).0[0].top_px as f32;
    let track = h.project.tracks.remove(0);
    h.project.tracks.push(track);
    h.frame(Vec::new());
    assert!(h.state.slide_px.get(&1).is_some_and(|&off| off < 0.0), "{:?}", h.state.slide_px);
    for _ in 0..60 {
        h.frame(Vec::new());
    }
    assert!(h.state.slide_px.is_empty());
    assert!(first_top < h.state.strips(&h.ctx, &h.project).0[2].top_px as f32);
}

#[test]
fn what_is_scrolled_out_of_the_lanes_ignores_the_pointer() {
    for (bottom_margin, reacts) in [(100.0, true), (-30.0, false)] {
        let mut h = Harness::new();
        // The middle of the first lane's waveform, below or above the bottom of the lanes.
        let y = lane_top(&h, 1) - PITCH as f32 / 2.0;
        h.bottom = y + bottom_margin;
        let (from, to) = (Pos2::new(500.0, y), Pos2::new(600.0, y));
        let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Secondary, pressed, modifiers: Default::default() };
        h.frame(vec![Event::PointerMoved(from)]);
        let mut events = h.frame(vec![button(from, true)]);
        events.extend(h.frame(vec![Event::PointerMoved(to)]));
        events.extend(h.frame(vec![button(to, false)]));
        assert_eq!(events.iter().any(|e| matches!(e, TrackEvent::RegionChanged(_))), reacts, "{events:?}");
    }
}

/// Interactive widgets of the header column, as laid out by the last frame.
fn header_widgets(h: &Harness) -> Vec<Rect> {
    h.ctx.viewport(|v| v.prev_pass.widgets.layers().flat_map(|(_, widgets)| widgets).filter(|w| w.sense.interactive() && w.rect.right() <= LANE_HEADER_WIDTH).map(|w| w.rect).collect())
}

#[test]
fn header_controls_fit_their_strip_at_every_display_scale() {
    for ppp in [1.0, 1.25, 1.5, 2.0] {
        let mut h = Harness::new();
        h.ctx.set_pixels_per_point(ppp);
        h.tools = Some(header_tools(&h.project, &Default::default(), &Default::default()));
        let pitch = strip_pitch_px(ppp) as f32 / ppp;
        for _ in 0..3 {
            h.frame(Vec::new());
        }
        // The source lane, expanded: the tool grid starts below the first strip's controls.
        let widgets = header_widgets(&h);
        let (tools, controls): (Vec<Rect>, Vec<Rect>) =
            widgets.iter().filter(|r| r.top() < lane_top(&h, 1) && r.height() > 8.0).partition(|r| r.height() == crate::kit::BUTTON && r.width() == crate::kit::BUTTON);
        assert!(!tools.is_empty() && controls.len() >= 8, "{ppp}: {widgets:?}");
        for c in &controls {
            assert!(c.bottom() <= pitch && tools.iter().all(|t| !t.intersects(*c)), "{ppp}: {c:?}");
        }
        h.project.tracks.iter_mut().for_each(|t| t.spectrogram_collapsed = true);
        for _ in 0..30 {
            h.frame(Vec::new());
        }
        let (strips, _) = h.state.strips(&h.ctx, &h.project);
        let lanes: Vec<(f32, f32)> = strips.iter().map(|s| (s.top_px as f32 / ppp, (s.top_px + s.height_px()) as f32 / ppp)).collect();
        let bottom = lanes[lanes.len() - 1].1;
        let in_lanes: Vec<Rect> = header_widgets(&h).into_iter().filter(|r| r.top() < bottom).collect();
        assert!(in_lanes.len() >= 8 * lanes.len(), "{ppp}: {in_lanes:?}");
        for r in in_lanes {
            assert!(lanes.iter().any(|&(top, end)| r.top() >= top && r.bottom() <= end - 1.0 / ppp), "{ppp}: {r:?} leaves its lane");
        }
        let (strips, content) = h.state.strips(&h.ctx, &h.project);
        assert!(strips.iter().all(|s| s.top_px % strip_pitch_px(ppp) == 0) && content % strip_pitch_px(ppp) == 0);
    }
}

fn region(a: f64, b: f64) -> Option<crate::view::RegionSelection> {
    crate::view::RegionSelection::normalised(a, b, 20.0)
}

/// Left-drags from `from` to `to` over a few frames; all the events of the gesture.
fn drag_left(h: &mut Harness, from: Pos2, to: Pos2) -> Vec<TrackEvent> {
    let mods = h.mods;
    let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: mods };
    let mut events = h.frame(vec![Event::PointerMoved(from)]);
    events.extend(h.frame(vec![button(from, true)]));
    for i in 1..=4 {
        let p = from + (to - from) * (i as f32 / 4.0);
        events.extend(h.frame(vec![Event::PointerMoved(p)]));
    }
    events.extend(h.frame(vec![button(to, false)]));
    events
}

fn wave_y(h: &Harness) -> f32 {
    lane_top(h, 1) - PITCH as f32 / 2.0
}

fn x_at(sec: f32) -> f32 {
    LANE_HEADER_WIDTH + sec * 100.0
}

fn is_offset(e: &TrackEvent) -> bool {
    matches!(e, TrackEvent::OffsetChanged { .. } | TrackEvent::OffsetDragBegan(_))
}

#[test]
fn a_region_handle_wins_over_the_offset_drag_within_its_zone_only() {
    let mut h = Harness::new();
    h.region = region(5.0, 10.0);
    let y = wave_y(&h);
    let inside_zone = x_at(5.0) + 7.0;
    let events = drag_left(&mut h, Pos2::new(inside_zone, y), Pos2::new(inside_zone + 100.0, y));
    assert!(!events.iter().any(is_offset), "{events:?}");
    assert!(events.iter().any(|e| matches!(e, TrackEvent::RegionChanged(Some(_)))));
    assert!(!events.iter().any(|e| matches!(e, TrackEvent::SeekRequested(_))));
    let start = h.region.unwrap().start_sec;
    assert!((start - 6.0).abs() < 0.2, "the start edge follows the drag: {start}");

    let mut h = Harness::new();
    h.region = region(5.0, 10.0);
    let outside = x_at(5.0) + 20.0;
    let events = drag_left(&mut h, Pos2::new(outside, y), Pos2::new(outside + 100.0, y));
    assert!(events.iter().any(is_offset), "away from the handles the offset drag is unchanged");
    assert!(!events.iter().any(|e| matches!(e, TrackEvent::RegionChanged(_))));
    assert_eq!(h.region, region(5.0, 10.0));
}

#[test]
fn handles_clamp_keep_the_minimum_and_snap_with_the_toggle_or_alt() {
    let mut h = Harness::new();
    h.region = region(5.0, 10.0);
    let yy = wave_y(&h);
    drag_left(&mut h, Pos2::new(x_at(10.0), yy), Pos2::new(x_at(4.0), yy));
    let r = h.region.unwrap();
    assert!(r.start_sec < r.end_sec && r.len_sec() >= crate::view::MIN_REGION_SEC - 1e-9, "{r:?}");

    let mut h = Harness::new();
    h.region = region(5.0, 10.0);
    drag_left(&mut h, Pos2::new(x_at(10.0), yy), Pos2::new(x_at(30.0), yy));
    assert!(h.region.unwrap().end_sec <= 20.0 + 1e-9);

    for (snapping, alt, snaps) in [(false, false, false), (true, false, true), (false, true, true), (true, true, false)] {
        let mut h = Harness::new();
        (h.region, h.snap, h.snapping) = (region(5.0, 10.0), vec![6.0], snapping);
        h.mods = egui::Modifiers { alt, ..Default::default() };
        drag_left(&mut h, Pos2::new(x_at(5.0), yy), Pos2::new(x_at(5.9), yy));
        let start = h.region.unwrap().start_sec;
        assert_eq!((start - 6.0).abs() < 1e-6, snaps, "snapping {snapping} alt {alt}: {start}");
    }
}

#[test]
fn a_right_drag_on_the_source_spectrogram_makes_the_region_only_while_the_notes_are_hidden() {
    let drag_right = |h: &mut Harness, from: Pos2, to: Pos2| {
        let button = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Secondary, pressed, modifiers: Default::default() };
        let mut events = h.frame(vec![Event::PointerMoved(from)]);
        events.extend(h.frame(vec![button(from, true)]));
        events.extend(h.frame(vec![Event::PointerMoved(to)]));
        events.extend(h.frame(vec![button(to, false)]));
        events
    };
    let mut h = Harness::new();
    let y = lane_top(&h, 0) + 20.0;
    let (from, to) = (Pos2::new(x_at(2.0), y), Pos2::new(x_at(6.0), y));
    h.project.source_track = h.project.tracks[0].id;
    h.frame(Vec::new());
    assert!(!drag_right(&mut h, from, to).iter().any(|e| matches!(e, TrackEvent::RegionChanged(_))), "without Alt the right drag is the marquee's");
    h.hidden = true;
    let events = drag_right(&mut h, from, to);
    assert!(events.iter().any(|e| matches!(e, TrackEvent::RegionChanged(Some(_)))), "{events:?}");
    let r = h.region.unwrap();
    assert!((r.start_sec - 2.0).abs() < 0.1 && (r.end_sec - 6.0).abs() < 0.1, "{r:?}");
    let clear = Pos2::new(x_at(7.0), y);
    assert!(drag_right(&mut h, clear, clear).iter().any(|e| matches!(e, TrackEvent::RegionChanged(None))), "a right click clears it");
}
