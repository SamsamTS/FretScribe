//! One frame of the editor screen: overview, lanes, notation panel, grid overlay and the event loop
//! that applies every widget event to the session.

use std::collections::HashMap;

use eframe::egui::{self, pos2, Context, Rect};
use fretscribe_analysis::notes::refine_pitch;
use fretscribe_core::repeat::{self, RepeatOverlap, SigFix, SourceCopies};
use fretscribe_core::{BeatKind, EditError, Project, TempoMap, Track};
use fretscribe_ui::kit::{self, Btn, ButtonKind as Bk, Modal};
use fretscribe_ui::note_editor::{self as ne, Effect, Env};
use fretscribe_ui::repeats as rp;
use fretscribe_ui::spectro::paint_seek_line;
use fretscribe_ui::staff_view::{StaffStyle, StaffViewEvent};
use fretscribe_ui::tab_view::{self, TabEdit, TabStyle, TabViewEvent};
use fretscribe_ui::tracks::{strip_pitch_px, SyncView, TrackEvent};
use fretscribe_ui::view::{RegionSelection, LANE_HEADER_WIDTH, MEASURE_HEADER_H};
use fretscribe_ui::NoteGrid;
use fretscribe_ui::{
    grid::Answers, GridEvent, GridOverlay, HeaderData, LaneSource, NavContext, NavRegions, OverviewEvent, OverviewTimeline, PitchView, SpectroEvent, StaffView, TabView, TimelineView, TrackLanes,
    ZoomStep,
};

use crate::session::Session;
use crate::{toolbar, Request};

/// Draws the whole editor and returns what the shell itself must do (dialogs, screens).
pub fn show(ui: &mut egui::Ui, s: &mut Session) -> Vec<Request> {
    let ctx = &ui.ctx().clone();
    s.alt_held = ctx.input(|i| i.modifiers.alt);
    let mut requests = toolbar::show(ui, s);
    let tracks = s.project.tracks.clone();
    if let Some(e) = &mut s.shown {
        e.project.tracks = tracks;
    }
    s.store.reference = (s.reference_track, s.project.track(s.reference_track).map_or(0.0, |t| t.offset_sec));
    let tempo = TempoMap::new(&s.project.measures);
    let audio_len = s.audio_len_sec.max(s.store.shared_audio_end(&s.project)).max(1.0);

    // Navigation runs first, on last frame's regions, so the overview, lanes and notation all draw the same view.
    if let Some(regions) = s.nav_regions {
        let (_, content_px) = s.lanes.strips(ctx, &s.project);
        s.ctl.run(ctx, &NavContext { regions, map: &tempo, audio_len_sec: audio_len, content_px, strip_pitch_px: strip_pitch_px(ctx.pixels_per_point()) });
    }

    // Overview timeline (whole file), above everything.
    let mut overview_events = Vec::new();
    let (overview_snap, mut lane_options) = (s.prefs().overview_snap, s.prefs().lane_options);
    // Margin-less on the right and 16 px on the left, so the strip spans exactly the main timeline (right of the lane headers).
    // The point at the bottom keeps the panel's separator line off the strip.
    let overview_frame = egui::Frame::new().fill(fretscribe_ui::theme::WINDOW_BG).inner_margin(egui::Margin { left: 16, right: 0, top: 0, bottom: 1 });
    let overview = egui::Panel::top("overview").frame(overview_frame).show(ui, |ui| {
        let view = s.ctl.current.timeline();
        let width = ctx.content_rect().width() - LANE_HEADER_WIDTH;
        let starts: Vec<f64> = s.project.measures.iter().map(|m| m.start_sec).collect();
        let source = s.project.source_track;
        let store = &s.store;
        let out = OverviewTimeline::new(audio_len, &view, width, |range, columns| store.peaks(source, (range.start, range.end), columns))
            .gutter(LANE_HEADER_WIDTH - 16.0)
            .measure_starts(&starts)
            .palette(fretscribe_ui::overview::WaveformPalette::from_rgba(&s.style.lut.colors))
            .playhead(s.ui.playhead_sec)
            .looping(s.ui.loop_enabled)
            .snapping(overview_snap)
            .lane_toggles(lane_options.show_notes_on_all, lane_options.show_onsets)
            .show(ui, &mut s.region);
        overview_events = out.events;
    });

    // Notation panel, pinned at the bottom; only its splitter resizes it.
    let mut staff_events = Vec::new();
    let mut tab_events = Vec::new();
    if s.staff_dirty {
        s.recompute_staff();
    }
    let view = s.ctl.current.timeline();
    let note_grid = NoteGrid::new(&tempo, &view, ctx.content_rect().width());
    // Fixed height: the sheet, the tool row and a tab strip tall enough for the rhythm stems. A collapse
    // button in the tool row leaves only that row.
    let tab_style = TabStyle::default();
    let strings = s.project.tuning.open_strings.len().max(1);
    let staff_style = StaffStyle { top_extra: tab_view::TOOLBAR_HEIGHT, ..StaffStyle::default() };
    let full_height = staff_style.height() + tab_style.height(strings, true);
    let height = tab_view::panel_height(ctx, s.ui.notation_collapsed, full_height);
    let mut tab_prefs = s.prefs().tab_options;
    let frame = egui::Frame::new().fill(fretscribe_ui::theme::WINDOW_BG);
    // A click on a part of the timeline that no widget claims.
    let mut background_seek = None;
    let panel = egui::Panel::bottom("notation").resizable(false).exact_size(height).frame(frame).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let selected = s.shown_selection();
        let shown = s.shown.as_ref().map_or(&s.project, |e| &e.project);
        let playhead = None;
        let mut collapsed = s.ui.notation_collapsed;
        let width = ui.available_width();
        let row = Rect::from_min_size(ui.cursor().min, egui::vec2(width, tab_view::TOOLBAR_HEIGHT));
        // The column left of the timeline has the toolbar's background.
        ui.painter().rect_filled(ui.max_rect().with_max_x(row.left() + LANE_HEADER_WIDTH), 0.0, fretscribe_ui::theme::PANEL_BG);
        if height <= tab_view::TOOLBAR_HEIGHT {
            ui.allocate_rect(row, egui::Sense::hover());
            let timeline = row.with_min_x(row.left() + LANE_HEADER_WIDTH);
            background_seek = click_seek(ui, timeline, &view);
            if tab_prefs.show_stems {
                tab_view::collapsed_stems(ui.painter(), timeline, &view, &note_grid, &tab_style, &s.staff);
            }
        } else {
            let sheet_lane = Rect::from_min_max(pos2(row.left(), row.bottom()), pos2(row.right(), row.bottom() + staff_style.height() - tab_view::TOOLBAR_HEIGHT));
            let out = StaffView { layout: &s.staff, selected: &selected, playhead, style: &staff_style, grid: &note_grid, timeline_offset: LANE_HEADER_WIDTH }.show(ui, &view);
            staff_events = out.events;
            let out = TabView {
                project: shown,
                times: &s.times,
                staff: Some(&s.staff),
                selected: &selected,
                playhead,
                style: &tab_style,
                opts: &s.tab_opts,
                prefs: tab_prefs,
                grid: &note_grid,
                timeline_offset: LANE_HEADER_WIDTH,
            }
            .show(ui, &view, &mut s.tab_state);
            tab_events = out.events;
            let (changed, events) = tab_view::notation_tools(ui, sheet_lane.with_max_y(ui.max_rect().bottom()), &mut s.ui.guitar_8vb, &mut s.ui.strict_beats, &mut tab_prefs);
            s.staff_dirty |= changed;
            tab_events.extend(events);
        }
        tab_view::collapse_button(ui, row, &mut collapsed);
        s.ui.notation_collapsed = collapsed;
    });
    s.prefs_mut().tab_options = tab_prefs;
    let notation_rect = panel.response.rect;
    // In the bar layer, below the bar lines, so the separator does not cut through them.
    let lines = fretscribe_ui::grid::bars_painter(ctx);
    let stroke = egui::Stroke::new(1.0_f32, fretscribe_ui::theme::BORDER);
    let tab_top = (notation_rect.top() + staff_style.height()).round();
    if tab_top < notation_rect.bottom() - 1.0 {
        lines.hline(notation_rect.left() + LANE_HEADER_WIDTH..=notation_rect.right(), tab_top, stroke);
    }
    let sheet_timeline = Rect::from_min_max(pos2(notation_rect.left() + LANE_HEADER_WIDTH, notation_rect.top()), notation_rect.max);
    if s.shown.is_some() && tab_top < notation_rect.bottom() - 1.0 {
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, kit::uid("notation_repeats"))).with_clip_rect(sheet_timeline);
        rp::wash(&painter, &tempo, &view, sheet_timeline);
    }

    // Lanes: the measure header then one lane per track.
    let mut grid_events = Vec::new();
    let mut lane_events = Vec::new();
    let mut spectro_events: Vec<SpectroEvent> = Vec::new();
    let mut source_pointer = None;
    let mut seek_origin = pos2(0.0, 0.0);
    egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
        let area = ui.available_rect_before_wrap();
        let timeline_left = area.left() + LANE_HEADER_WIDTH;
        let lanes = Rect::from_min_max(pos2(area.left(), area.top() + MEASURE_HEADER_H), area.max);
        seek_origin = pos2(timeline_left, area.top());
        // The corner above the track headers shares the toolbar's background and captions like its groups.
        let corner = Rect::from_min_max(area.left_top(), pos2(timeline_left, lanes.top()));
        ui.painter().rect_filled(corner, 0.0, fretscribe_ui::theme::WINDOW_BG);
        kit::caption_at(ui, corner.center(), "Tracks");
        // The sheet and tab share the timeline, so they scroll and zoom it like the grid does.
        let notation_timeline = Rect::from_min_max(pos2(timeline_left, notation_rect.top()), notation_rect.max);
        s.nav_regions = Some(NavRegions { grid: Rect::from_min_max(seek_origin, area.max).union(notation_timeline), lanes });
        let view = s.ctl.current.timeline();
        let pitch = PitchView::from(s.ctl.pitch.current);
        // Registered before the lanes, so their widgets are above it.
        background_seek = background_seek.or(click_seek(ui, Rect::from_min_max(pos2(timeline_left, lanes.top()), area.max), &view));
        // Region edges snap to the current grid subdivisions (the measure starts when it has none).
        let mut region_points: Vec<f64> = (0..tempo.len()).flat_map(|i| tempo.grid_lines(i, &s.ui.snap_grid).into_iter().map(|(sec, _)| sec).chain([tempo.measure_start_sec(i)])).collect();
        region_points.extend((!tempo.is_empty()).then(|| tempo.measure_end_sec(tempo.len() - 1, audio_len)));
        let notes_hidden = ctx.input(|i| i.modifiers.alt) && s.editor.alt_hides();
        let sync = sync_views(s);
        let mut tools = fretscribe_ui::note_editor::header_tools(&s.project, &s.editor.selection, &s.keymap);
        tools.iter_mut().filter(|_| notes_hidden || s.edit_measures).for_each(|b| b.enabled = false);
        let harmony = s.lane_harmony();
        let ghost = s.editor.ghost.clone().map(|mut g| {
            g.glyphs.iter_mut().for_each(|x| (x.start_sec, x.end_sec) = (x.start_sec + s.gesture_offset, x.end_sec + s.gesture_offset));
            if s.shown.is_some() {
                rp::split_ghost(&mut g, &s.project, &fretscribe_core::TempoMap::new(&s.project.measures));
            }
            g
        });
        let selected = s.shown_selection();
        let info = s.editor.draw_info();
        let highlighted = s.with_copies(&s.editor.marquee_hits);
        let out = TrackLanes {
            project: s.shown.as_ref().map_or(&s.project, |e| &e.project),
            source: &s.store,
            style: &s.style,
            times: &s.times,
            selected: &selected,
            highlighted: &highlighted,
            tools: Some(&tools),
            harmony: harmony.as_ref(),
            measures_edited: s.edit_measures,
            region: s.region,
            region_snap: &region_points,
            region_snapping: overview_snap,
            audio_len_sec: audio_len,
            notes_hidden,
            synth_solo: s.ui.synth_solo,
            wheel_rows: s.ctl.wheel_rows,
            options: lane_options,
            ghost: ghost.as_ref(),
            info: &info,
            reference_track: s.reference_track,
            sync: &sync,
            focus: s.ui.focus_enabled.then(|| {
                let open = &s.project.tuning.open_strings;
                let (lo, hi) = (open.iter().min().copied().unwrap_or(40), open.iter().max().copied().unwrap_or(64));
                (f32::from(lo) + f32::from(s.project.capo), f32::from(hi) + f32::from(s.project.capo) + 24.0, s.ui.focus_strength)
            }),
        }
        .show(ui, lanes, &view, &pitch, s.ctl.offset_y(ctx.pixels_per_point()), &mut s.lanes);
        s.sync_open = None;
        lane_options = out.options;
        lane_events = out.events;
        source_pointer = out.source_pointer;
        let source_id = s.project.source_track;
        for (id, e) in out.spectro {
            if id == source_id || matches!(e, SpectroEvent::SeekRequested(_)) {
                spectro_events.push(e);
            }
        }
        let timeline = Rect::from_min_max(seek_origin, area.max);
        let note_drawing = source_pointer.as_ref().map(|p| p.geometry.rect);
        let header = HeaderData { region: s.region, audio_len_sec: audio_len, ignored: s.project.ignored_head() };
        let offset = crate::harmony::source_offset(&s.project);
        let points: Vec<f64> = s.project.harmony.pins.iter().map(|p| p + offset).collect();
        // While the measures are edited everything else is dimmed and the bar lines run, and can be dragged, from the header to the bottom of the tab.
        let span = Rect::from_min_max(timeline.min, pos2(timeline.right(), notation_rect.bottom()));
        // Same layer as the bar lines, below them: the dimming must not darken them.
        let dim = fretscribe_ui::grid::bars_painter(ctx);
        let shade = if s.edit_measures { egui::Color32::from_black_alpha(120) } else { egui::Color32::TRANSPARENT };
        // The notes lie above the grid and bar lines; while the measures are edited, below the dimming.
        let mut notes = out.notes;
        if s.edit_measures {
            notes.drain(..).for_each(|n| n.paint(&dim));
        }
        dim.rect_filled(Rect::from_min_max(pos2(timeline_left, lanes.top()), area.max), 0.0, shade);
        dim.rect_filled(sheet_timeline, 0.0, shade);
        let grid = GridOverlay::new(&tempo, &view, &s.ui.snap_grid)
            .note_policy(s.ui.note_policy)
            .passthrough(note_drawing.filter(|_| !s.edit_measures))
            .editable(s.edit_measures)
            .points(&points)
            .with_header(header)
            .span_bottom(span.bottom());
        let below = Rect::from_min_max(pos2(timeline.left(), notation_rect.top()), span.max);
        if s.edit_measures {
            egui::Area::new(kit::uid("notation_bar_hits")).order(egui::Order::Foreground).fixed_pos(below.min).show(ctx, |ui| {
                ui.set_clip_rect(below);
                grid.bar_hits(ui, timeline, below, 1, &mut grid_events);
            });
        }
        grid_events.extend(grid.show(ui, timeline));
        let painter = fretscribe_ui::grid::bars_painter(ctx);
        notes.into_iter().for_each(|n| n.paint(&painter));
    });
    // Before the events: the overview's toggles change them too.
    s.prefs_mut().lane_options = lane_options;
    // The grid continues through the notation panel with the same time axis.
    let notation_timeline = Rect::from_min_max(pos2(notation_rect.left() + LANE_HEADER_WIDTH, notation_rect.top()), notation_rect.max);
    let notation_ui = egui::Area::new(kit::uid("notation_grid")).order(egui::Order::Foreground).fixed_pos(notation_timeline.min).interactable(false);
    notation_ui.show(ctx, |ui| {
        ui.set_clip_rect(notation_timeline);
        let view = s.ctl.current.timeline();
        paint_grid_lines(ui, &note_grid, &view, notation_timeline);
    });

    if let Some(sec) = background_seek {
        s.seek_snapped(sec);
    }
    paint_seek_line(ctx, seek_origin.x + s.ctl.current.timeline().sec_to_x(s.ui.playhead_sec), seek_origin.y + MEASURE_HEADER_H, seek_origin.x);
    // Header column separator, from the overview down to the window bottom except beside the notation toolbar.
    let sep = ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, kit::uid("header_separator")));
    let stroke = egui::Stroke::new(1.0_f32, fretscribe_ui::theme::BORDER);
    let x = seek_origin.x.round();
    sep.vline(x, overview.response.rect.top()..=ctx.content_rect().bottom(), stroke);
    sep.vline((x - fretscribe_ui::staff_view::NOTATION_HEAD_W).round(), notation_rect.top()..=ctx.content_rect().bottom(), stroke);
    // The notation panel's shadow on the lanes, over their bar and seek lines.
    let above = Rect::everything_above(notation_rect.top());
    sep.with_clip_rect(above.intersect(ctx.content_rect())).add(fretscribe_ui::theme::PANEL_SHADOW.as_shape(notation_rect, 0.0));

    // ---- events -------------------------------------------------------------------------
    for e in overview_events {
        handle_overview(s, e);
    }
    for e in lane_events {
        handle_track_event(s, e, &mut requests);
    }
    for e in grid_events {
        handle_grid(s, e, audio_len, Answers::default());
    }
    // While the measures are edited, notes are only looked at.
    let looking = s.edit_measures;
    for e in staff_events.into_iter().filter(|e| !looking || matches!(e, StaffViewEvent::SeekRequested(_))) {
        match e {
            StaffViewEvent::NoteClicked { id, ctrl, shift } => click_note(s, s.source(id), ctrl, shift),
            StaffViewEvent::NoteContext(id) => s.editor.selection.set(vec![s.source(id)]),
            StaffViewEvent::SeekRequested(sec) => s.seek(sec),
            StaffViewEvent::Marquee { ids, add } => s.editor.selection.marquee(&sources(s, ids), add),
            StaffViewEvent::ClearSelection => s.editor.selection.clear(),
        }
    }
    for e in tab_events {
        handle_tab(s, e);
    }
    note_editing(ctx, s, spectro_events, source_pointer);
    requests
}

/// The time clicked in `rect`, whose left edge is the timeline's.
fn click_seek(ui: &mut egui::Ui, rect: Rect, view: &TimelineView) -> Option<f64> {
    let response = ui.interact(rect, ui.scope_id().with("background_seek"), egui::Sense::click());
    kit::click_pos(&response).map(|p| view.x_to_sec(p.x - rect.left()))
}

/// Tracks being aligned, or with candidates against the current reference track.
fn sync_views(s: &Session) -> Vec<SyncView> {
    let views = s.project.tracks.iter().map(|t| {
        let running = s.jobs.sync.iter().any(|(id, _)| *id == t.id);
        let known = s.analyses.sync.get(&t.id).filter(|(r, _)| *r == s.reference_track).map(|(_, c)| c.as_slice()).unwrap_or_default();
        let candidates = known.iter().map(|c| (c.offset_sec, format!("{:.0}%{}", c.confidence * 100.0, c.note.as_deref().map_or(String::new(), |n| format!(" \u{b7} {n}"))))).collect();
        SyncView { track: t.id, running, candidates, open: s.sync_open == Some(t.id) }
    });
    views.filter(|v| v.running || !v.candidates.is_empty()).collect()
}

fn track_mut(p: &mut Project, id: u64) -> Option<&mut Track> {
    p.tracks.iter_mut().find(|t| t.id == id)
}

fn paint_grid_lines(ui: &egui::Ui, grid: &NoteGrid, view: &fretscribe_ui::TimelineView, rect: Rect) {
    let painter = ui.painter_at(rect);
    // Beats only: the bar lines run through here in their own layer.
    for &(sec, _) in grid.lines().iter().filter(|l| l.1 != BeatKind::Measure) {
        let x = rect.left() + view.sec_to_x(sec);
        painter.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_premultiplied(83, 83, 83, 22)));
    }
}

fn click_note(s: &mut Session, id: u64, ctrl: bool, shift: bool) {
    let ids = &mut s.editor.selection.ids;
    if ctrl {
        match ids.iter().position(|i| *i == id) {
            Some(p) => {
                ids.remove(p);
            }
            None => ids.push(id),
        }
    } else if shift {
        if !ids.contains(&id) {
            ids.push(id);
        }
    } else {
        s.editor.selection.set(vec![id]);
        s.editor.selection.anchor = Some(id);
    }
}

fn handle_overview(s: &mut Session, e: OverviewEvent) {
    match e {
        OverviewEvent::SeekRequested(sec) => s.seek(sec),
        OverviewEvent::RegionChanged(r) => {
            s.region = r;
            s.ui.selected_region = r.map(|r| (r.start_sec, r.end_sec));
            s.player_resync(false);
        }
        OverviewEvent::ViewportChanged { scroll_sec, pixels_per_sec } => {
            let mut v = s.ctl.target.timeline();
            (v.scroll_sec, v.pixels_per_sec) = (scroll_sec, pixels_per_sec);
            s.ctl.set_target(v);
        }
        OverviewEvent::Zoom(ZoomStep::Fit) => s.ctl.set_target(TimelineView::new(0.0, s.ctl.width() / s.audio_len_sec.max(1.0))),
        OverviewEvent::Zoom(step) => {
            let notch = if step == ZoomStep::In { 1.0 } else { -1.0 };
            s.ctl.zoom_at_centre(&TempoMap::new(&s.project.measures), notch);
        }
        OverviewEvent::SnapToggled(on) => s.prefs_mut().overview_snap = on,
        OverviewEvent::NotesOnAllLanesToggled(on) => s.prefs_mut().lane_options.show_notes_on_all = on,
        OverviewEvent::OnsetsToggled(on) => s.prefs_mut().lane_options.show_onsets = on,
    }
}

/// Applies a mixer change (volume, mute, solo) outside the undo history and updates the player.
fn mix_changed(s: &mut Session, change: impl FnOnce(&mut Project)) {
    change(&mut s.project);
    s.player_resync(false);
}

fn handle_track_event(s: &mut Session, e: TrackEvent, requests: &mut Vec<Request>) {
    match e {
        TrackEvent::VolumeChanged { id, volume } => mix_changed(s, |p| track_mut(p, id).map(|t| t.volume = volume).unwrap_or_default()),
        TrackEvent::MuteToggled(id) => mix_changed(s, |p| track_mut(p, id).map(|t| t.muted = !t.muted).unwrap_or_default()),
        TrackEvent::SoloToggled { id, exclusive } => {
            let on = s.project.track(id).is_some_and(|t| !t.solo);
            s.ui.synth_solo &= !on;
            mix_changed(s, |p| {
                for t in &mut p.tracks {
                    if t.id == id {
                        t.solo = on;
                    } else if exclusive {
                        t.solo = false;
                    }
                }
            });
        }
        TrackEvent::SeekRequested(sec) => s.seek_snapped(sec),
        TrackEvent::NoteAction(a) if !s.edit_measures => s.tool_actions.push(a),
        TrackEvent::NoteAction(_) => {}
        TrackEvent::RegionChanged(r) => handle_overview(s, OverviewEvent::RegionChanged(r)),
        TrackEvent::CollapseToggled(id) => {
            if let Some(t) = track_mut(&mut s.project, id) {
                t.spectrogram_collapsed = !t.spectrogram_collapsed;
            }
        }
        TrackEvent::OffsetChanged { id, offset_sec, move_notes } => s.shift_track(id, offset_sec, move_notes),
        TrackEvent::OffsetDragBegan(_) => s.offset_drag = Some(false),
        TrackEvent::OffsetDragEnded(_) => s.offset_drag = None,
        TrackEvent::OffsetDragCancelled => s.cancel_offset_drag(),
        TrackEvent::HarmonyEdit { keys, spans, text } if !s.edit_measures => s.set_harmony(keys, &spans, &text),
        TrackEvent::HarmonyEdit { .. } => {}
        TrackEvent::RenameRequested { id, name } => {
            s.edit("Rename track", |p| track_mut(p, id).map(|t| t.name = name).ok_or(EditError::UnknownTrack(id)));
        }
        TrackEvent::RemoveRequested(id) => {
            s.edit("Remove track", |p| p.remove_track(id).map(|_| ()));
            s.sync_tracks();
            s.player_resync(true);
        }
        TrackEvent::ReorderRequested { id, new_index } => {
            s.edit("Reorder tracks", |p| p.move_track(id, new_index));
        }
        TrackEvent::SyncRequested(id) => s.start_sync(id),
        TrackEvent::SetReference(id) => s.reference_track = id,
        TrackEvent::SetSource(id) => {
            s.edit("Set source track", |p| {
                if p.track(id).is_none() {
                    Err(EditError::UnknownTrack(id))
                } else {
                    p.source_track = id;
                    Ok(())
                }
            });
        }
        TrackEvent::RoleChanged { id, role } => {
            s.edit("Change track role", |p| track_mut(p, id).map(|t| t.role = role).ok_or(EditError::UnknownTrack(id)));
        }
        TrackEvent::UseForBeatsChanged { id, on } => {
            s.edit("Use for beat analysis", |p| track_mut(p, id).map(|t| t.use_for_beats = on).ok_or(EditError::UnknownTrack(id)));
        }
        TrackEvent::AddTrackRequested => requests.push(Request::AddTrack),
    }
}

/// Selects measure `index` as the region, or with `extend` the range from the last clicked measure.
fn select_measures(s: &mut Session, index: usize, extend: bool, audio_len: f64) {
    let measures = &s.project.measures;
    let Some(clicked) = measures.get(index) else { return };
    let anchor = s.measure_anchor.filter(|_| extend).and_then(|id| measures.iter().position(|m| m.id == id));
    if anchor.is_none() {
        s.measure_anchor = Some(clicked.id);
    }
    let anchor = anchor.unwrap_or(index);
    let (first, last) = (anchor.min(index), anchor.max(index));
    let end = TempoMap::new(measures).grid_end_sec(last);
    let region = RegionSelection::normalised(measures[first].start_sec, end, audio_len);
    handle_overview(s, OverviewEvent::RegionChanged(region));
}

fn handle_grid(s: &mut Session, e: GridEvent, audio_len: f64, answers: Answers) {
    match e {
        GridEvent::MeasureSelected { index, extend } => return select_measures(s, index, extend, audio_len),
        GridEvent::MeasureLoopRequested(index) => {
            let covered = s.project.measures.get(index).zip(s.region).is_some_and(|(m, r)| r.contains(m.start_sec + m.nominal_duration_sec() / 2.0));
            if !covered {
                select_measures(s, index, false, audio_len);
            }
            s.ui.loop_enabled = true;
            s.player_resync(false);
            return;
        }
        GridEvent::SeekRequested(sec) => return s.seek(sec),
        GridEvent::PointCleared { index } => return s.clear_point(index),
        GridEvent::MeasureMoved { index, new_start_sec, ripple, policy } => return s.move_barline(index, new_start_sec, ripple, policy),
        GridEvent::MeasureRevealRequested(index) => {
            if let Some(m) = s.project.measures.get(index) {
                s.ctl.jump_to(m.start_sec + m.nominal_duration_sec() / 2.0);
            }
            return;
        }
        _ => {}
    }
    // Copies past the end of the grid are left out.
    let dropped = match &e {
        GridEvent::CopyMeasures { at, from, times } => (at + from.len() * times).saturating_sub(s.project.measures.len()),
        _ => 0,
    };
    match e.apply(&mut s.project, answers) {
        Some(Ok(edit)) => {
            s.push(edit, false);
            if dropped > 0 {
                s.toast(format!("{dropped} measure{} past the end of the grid {} not copied", if dropped == 1 { "" } else { "s" }, if dropped == 1 { "was" } else { "were" }), true);
            }
        }
        Some(Err(err @ (EditError::NeedsConfirmation { .. } | EditError::RepeatConflict { .. } | EditError::SignatureMismatch | EditError::HasCopies { .. }))) => {
            s.pending_edit = Some((e, answers, err))
        }
        Some(Err(err)) => s.toast(err.to_string(), true),
        None => {}
    }
}

/// The source notes of `ids`, once each.
fn sources(s: &Session, ids: Vec<u64>) -> Vec<u64> {
    let mut out: Vec<u64> = Vec::new();
    for id in ids {
        let id = s.source(id);
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

fn handle_tab(s: &mut Session, e: TabViewEvent) {
    if s.edit_measures && !matches!(e, TabViewEvent::SeekRequested(_)) {
        return;
    }
    match e {
        TabViewEvent::NoteClicked { id, ctrl, shift } => click_note(s, s.source(id), ctrl, shift),
        TabViewEvent::SeekRequested(sec) => s.seek(sec),
        TabViewEvent::Edit(mut edit) => {
            match &mut edit {
                TabEdit::SetString { ids, .. } | TabEdit::MoveString { ids, .. } | TabEdit::Cycle { ids, .. } | TabEdit::Lock { ids } | TabEdit::Reset { ids } | TabEdit::Legato { ids } => {
                    *ids = sources(s, std::mem::take(ids))
                }
                TabEdit::SetLink { id, .. } => *id = s.source(*id),
            }
            let backwards = s.prefs().tab_options.propagate_backwards;
            match tab_view::apply(&mut s.project, &edit, &s.tab_opts, backwards) {
                Ok(applied) => s.push(applied.edit, false),
                Err(err) => s.toast(err.to_string(), true),
            }
        }
        TabViewEvent::ReinferRequested => s.reinfer_tab(),
        TabViewEvent::Marquee { ids, add } => {
            s.editor.selection.marquee(&sources(s, ids), add);
        }
        TabViewEvent::ClearSelection => s.editor.selection.clear(),
    }
}

/// Feeds the source lane's pointer data to the note editor and applies its effects.
fn note_editing(ctx: &Context, s: &mut Session, events: Vec<SpectroEvent>, pointer: Option<fretscribe_ui::tracks::LanePointer>) {
    let Some(pointer) = pointer.filter(|_| !s.edit_measures) else {
        s.tool_actions.clear();
        for e in events {
            if let SpectroEvent::SeekRequested(sec) = e {
                s.seek_snapped(sec);
            }
        }
        return;
    };
    let pitch_ref = s.project.pitch_ref();
    let source_id = s.project.source_track;
    let hovered = pointer.hovered_note.map(|h| s.source(h.0));
    let geometry = pointer.geometry;
    let tempo = fretscribe_core::TempoMap::new(&s.project.measures);
    // A gesture on a copy acts on its source: it keeps the anchor of the last quiet moment.
    if !(s.editor.is_busy() || s.editor.in_mode()) || s.editor.is_pasting() {
        if let Some(p) = ctx.input(|i| i.pointer.latest_pos()) {
            s.gesture_anchor = geometry.x_to_sec(p.x);
        }
    }
    let anchor = s.gesture_anchor;
    let fold = |sec: f64| repeat::fold(&tempo, &s.project.measures, sec, anchor);
    let offset = anchor - fold(anchor);
    let mut collected = {
        let spec = s.store.tracks.get(&source_id).map(|t| &t.spectrogram);
        let refine = |sec: f64, midi: f32| spec.map_or(midi, |sp| refine_pitch(sp, &pitch_ref, sec, midi));
        let src = ne::SourcePointer {
            geometry: pointer.geometry,
            visible: pointer.visible,
            scene: &pointer.scene,
            hovered_note: pointer.hovered_note,
            pitch_ruler: pointer.pitch_ruler,
            notes: &s.project.notes,
            times: &s.times,
        };
        ne::collect(ctx, &src, &events, &s.editor, &s.keymap, &refine)
    };
    let px_per_sec = s.ctl.current.pixels_per_sec;
    let mut snap_grid: Option<fretscribe_core::SnapGrid> = None;
    let tool_inputs = std::mem::take(&mut s.tool_actions).into_iter().map(ne::Input::Action);
    if s.shown.is_some() {
        let src = |hit: &mut Option<(u64, fretscribe_ui::spectro::HitZone)>| *hit = hit.map(|(id, z)| (s.source(id), z));
        let folding = !s.editor.is_marquee();
        // Inputs of a gesture that may cross a boundary stay as the pointer gave them.
        for input in collected.inputs.iter_mut().filter(|i| !s.editor.crosses(i)) {
            match input {
                ne::Input::Press { button, at, mods } => {
                    src(&mut at.hit);
                    // A marquee (right on empty space, or Ctrl + right) stays where the pointer is.
                    let marquee = *button == ne::Button::Right && (at.hit.is_none() || mods.ctrl);
                    at.sec = if folding && !marquee { fold(at.sec) } else { at.sec };
                }
                ne::Input::Move { at, .. } | ne::Input::Release { at, .. } => {
                    src(&mut at.hit);
                    at.sec = if folding { fold(at.sec) } else { at.sec };
                }
                ne::Input::Spectro(SpectroEvent::DrawBegan { time_sec, .. } | SpectroEvent::DrawMoved { time_sec, .. } | SpectroEvent::DrawEnded { time_sec, .. }, _) if folding => {
                    *time_sec = fold(*time_sec)
                }
                _ => {}
            }
        }
        collected.open_exact = collected.open_exact.map(|id| s.source(id));
    }
    for input in tool_inputs.chain(collected.inputs) {
        // Such a gesture edits a copy of the expanded notes, written back to the sources.
        let mut scratch = s.shown.as_ref().filter(|_| s.editor.crosses(&input)).map(|e| e.flat());
        let selected = s.editor.selection.ids.clone();
        let grid = snap_grid.get_or_insert_with(|| s.ui.snap_grid.clone());
        let mut effects = {
            let shown = s.shown.as_ref().filter(|_| scratch.is_none());
            let project = scratch.as_mut().unwrap_or(&mut s.project);
            let mut env = Env { project, shown, grid, tempo: &tempo, px_per_sec, threshold_px: 12.0, hovered, playhead_sec: s.ui.playhead_sec };
            s.editor.handle(&mut env, input)
        };
        if let Some(after) = &scratch {
            write_back(s, after, &mut effects, selected);
        }
        // A cycled note need not be selected.
        let mut cycled = None;
        for effect in effects.drain(..) {
            match effect {
                Effect::Seek(sec) => s.seek_snapped(sec),
                Effect::Edit { edit, cycle, affected } => {
                    cycled = cycle.as_ref().map(|c| c.1.clone());
                    s.push_note_edit(*edit, cycle, &affected)
                }
                Effect::Message(m) => s.toast_action(m, cycled.take().unwrap_or_else(|| s.editor.selection.ids.clone())),
                Effect::OpenExact(id) => open_exact(s, &geometry, id),
                Effect::CopyText(text) => ctx.copy_text(text),
                Effect::RequestPaste => ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste),
            }
        }
    }
    s.gesture_offset = if s.editor.is_crossing() { 0.0 } else { offset };
    if let Some(id) = collected.open_exact {
        open_exact(s, &geometry, id);
    }
    let outline = hovered.and_then(|id| s.times.start_sec(id)).and_then(|sec| tempo.index_of(tempo.sec_to_pos(sec).measure));
    if let Some(i) = outline.filter(|_| s.shown.is_some()) {
        let rect = pointer.visible;
        let view = s.ctl.current.timeline();
        let area = Rect::from_min_max(pos2(rect.left() - view.sec_to_x(0.0), rect.top()), rect.max);
        rp::outline(&kit::overlay_painter(ctx, egui::Order::Foreground, kit::uid("repeat_outline")).with_clip_rect(rect), &tempo, &view, area, &[i], 0.8);
    }
    let painter = kit::overlay_painter(ctx, egui::Order::Foreground, kit::uid("note_overlay")).with_clip_rect(pointer.visible);
    ne::paint_overlay(&painter, &geometry, &s.editor);
}

/// Turns the edit a gesture made on the expanded notes `after` into one of the project, and points its
/// effects and the selection at the source notes.
fn write_back(s: &mut Session, after: &Project, effects: &mut Vec<Effect>, selected: Vec<u64>) {
    let mut ids = HashMap::new();
    if let Some(shown) = &s.shown {
        for effect in effects.iter_mut() {
            let Effect::Edit { edit, .. } = effect else { continue };
            match s.project.write_back(edit.label(), shown, after) {
                Ok((written, new)) => (**edit, ids) = (written, new),
                Err(e) => {
                    s.editor.selection.set(selected);
                    effects.clear();
                    effects.push(Effect::Message(e.to_string()));
                    return;
                }
            }
        }
    }
    let mut selection = std::mem::take(&mut s.editor.selection.ids);
    let source = |list: &mut Vec<u64>| list.iter_mut().for_each(|id| *id = ids.get(id).copied().unwrap_or_else(|| s.source(*id)));
    source(&mut selection);
    for effect in effects {
        if let Effect::Edit { cycle, affected, .. } = effect {
            source(affected);
            if let Some((_, list)) = cycle {
                source(list);
            }
        }
    }
    s.editor.selection.ids = selection;
}

fn open_exact(s: &mut Session, geo: &fretscribe_ui::spectro::SpectroGeometry, id: u64) {
    s.exact = ne::fields_for(&s.project, id);
    s.exact_at = s.project.notes.iter().find(|n| n.id == id).zip(s.times.start_sec(id).zip(s.times.end_sec(id))).map(|(n, (a, b))| {
        let (y, h) = (geo.midi_to_y(f32::from(n.midi)), geo.metrics().height_px / 2.0);
        Rect::from_min_max(pos2(geo.sec_to_x(a), y - h), pos2(geo.sec_to_x(b), y + h))
    });
}

/// Dialogs over the editor: exact edit, delete confirmation, export.
pub fn dialogs(ctx: &Context, s: &mut Session) {
    exact_window(ctx, s);
    confirm_edit(ctx, s);
    confirm_analyse(ctx, s);
    crate::export_form::show(ctx, s);
}

fn exact_window(ctx: &Context, s: &mut Session) {
    let Some(mut f) = s.exact.take() else { return };
    const BUTTONS: [Btn; 2] = [Btn::cancel(), Btn::new("Apply", "check", Bk::Primary)];
    let mut modal = Modal::new("Exact edit", &BUTTONS).width(300.0);
    if let Some(at) = s.exact_at {
        modal = modal.anchor(at);
    }
    let (picked, ()) = modal.show(ctx, "exact", |ui| {
        let label = |ui: &mut egui::Ui, text: &str| {
            ui.add_sized([110.0, 0.0], egui::Label::new(egui::RichText::new(text).color(fretscribe_ui::theme::HINT)));
        };
        for (text, (bar, beat)) in [("Start bar / beat", &mut f.start), ("End bar / beat", &mut f.end)] {
            ui.horizontal(|ui| {
                label(ui, text);
                kit::input(ui, bar, 56.0);
                kit::input(ui, beat, ui.available_width());
            });
        }
        ui.horizontal(|ui| {
            label(ui, "Pitch");
            kit::input(ui, &mut f.pitch, ui.available_width());
        });
        ui.horizontal(|ui| {
            label(ui, "String");
            let mut locked = f.string.is_some();
            kit::checkbox(ui, &mut locked, "lock");
            f.string = locked.then(|| f.string.unwrap_or(0));
            if let Some(v) = f.string.as_mut() {
                let r = ui.add(egui::DragValue::new(v).range(0..=11));
                kit::reset_on_double_click(ui, &r, v, 0);
            }
        });
    });
    if picked == Some(1) {
        match ne::apply_exact(&mut s.project, &f) {
            Ok(edit) => {
                s.push(edit, false);
                return;
            }
            Err(e) => s.toast(e.to_string(), true),
        }
    }
    if picked != Some(0) {
        s.exact = Some(f);
    }
}

/// Asks what an edit of the measures still needs to know.
fn confirm_edit(ctx: &Context, s: &mut Session) {
    let Some((_, mut answers, error)) = s.pending_edit.as_ref().map(|(e, a, err)| (e, *a, err)) else { return };
    let (title, text, choices): (&str, String, Vec<(Btn, bool)>) = match *error {
        EditError::NeedsConfirmation { .. } => ("Delete measure?", "This measure contains notes. Deleting it removes them too.".to_owned(), vec![(Btn::new("Delete", "trash", Bk::Destructive), true)]),
        EditError::RepeatConflict { notes, can_move } => {
            let what = match notes {
                0 => "Copied measures are in the way.".to_owned(),
                1 => "1 note is in the way.".to_owned(),
                n => format!("{n} notes are in the way."),
            };
            let stuck = if can_move { "" } else { "\nNothing can move: there are not enough empty measures further on." };
            let choices = vec![(Btn::new("Overwrite", "trash", Bk::Destructive), true), (Btn::new("Move them further on", "check", Bk::Primary), can_move)];
            ("No empty room", format!("{what}{stuck}"), choices)
        }
        EditError::SignatureMismatch => (
            "Other time signature",
            "The copied measures have another time signature than the ones they go to. Change it there, and keep:".to_owned(),
            vec![(Btn::new("The barlines (tempo changes)", "check", Bk::Primary), true), (Btn::new("The tempo (barlines move)", "check", Bk::Primary), true)],
        ),
        EditError::HasCopies { copies } => (
            "This measure is copied",
            format!("What becomes of its {copies} cop{}?", if copies == 1 { "y" } else { "ies" }),
            vec![(Btn::new("Expand copies", "check", Bk::Primary), true), (Btn::new("Empty them too", "trash", Bk::Destructive), true)],
        ),
        _ => return,
    };
    let buttons: Vec<Btn> = std::iter::once(Btn::cancel()).chain(choices.iter().map(|c| c.0)).collect();
    let enabled: Vec<bool> = std::iter::once(true).chain(choices.iter().map(|c| c.1)).collect();
    let (picked, ()) = Modal::new(title, &buttons).enabled(&enabled).show(ctx, "confirm_edit", |ui| {
        ui.label(text);
    });
    let Some(picked) = picked else { return };
    match (error, picked) {
        (_, 0) => {
            s.pending_edit = None;
            return;
        }
        (EditError::NeedsConfirmation { .. }, _) => answers.delete_notes = true,
        (EditError::RepeatConflict { .. }, n) => answers.overlap = Some(if n == 1 { RepeatOverlap::Overwrite } else { RepeatOverlap::Move }),
        (EditError::SignatureMismatch, n) => answers.signature = Some(if n == 1 { SigFix::KeepBarlines } else { SigFix::KeepTempo }),
        (_, n) => answers.copies = Some(if n == 1 { SourceCopies::Expand } else { SourceCopies::Clear }),
    }
    if let Some((event, ..)) = s.pending_edit.take() {
        handle_grid(s, event, s.audio_len_sec, answers);
    }
}

fn confirm_analyse(ctx: &Context, s: &mut Session) {
    if !s.confirm_analyse {
        return;
    }
    const BUTTONS: [Btn; 2] = [Btn::cancel(), Btn::new("Analyse", "check", Bk::Primary)];
    let (picked, ()) = Modal::new("Analyse the measures?", &BUTTONS).show(ctx, "analyse_measures", |ui| {
        ui.label("The project has several time signatures. The analysis gives every measure the same one.");
    });
    if picked.is_some() {
        s.confirm_analyse = false;
    }
    if picked == Some(1) {
        s.start_analyse();
    }
}
