//! The chord and key strip of the source lane: successive equal values are one block.

use std::ops::Range;

use egui::{pos2, text::LayoutJob, vec2, Color32, CursorIcon, FontId, Key as Keyboard, Mesh, Modifiers, PointerButton, Rect, Sense, Stroke, TextFormat, Ui};
use fretscribe_analysis::harmony::BeatHarmony;
use fretscribe_core::{chord_label, key_label, parse_chord, Harmony, NO_CHORD};

use super::events::TrackEvent;
use crate::overview::WaveformPalette;
use crate::view::TimelineView;
use crate::{kit, popups, theme};

const PAD: f32 = 4.0;
/// A click waits this long for a second one before it seeks.
/// Around every block, so twice as much between two.
const MARGIN: f32 = 1.5;
const RADIUS: f32 = 3.0;
/// The part of the palette used, from 0% to 100% confidence: its top end is too bright.
const COLOR_RANGE: (f32, f32) = (0.2, 0.5);
const POPUP_W: f32 = 208.0;
const APPLY: f32 = 32.0;
/// Grab zone of a block edge.
const EDGE_GRAB: f32 = 8.0;
const UNKNOWN_TIP: &str = "Not a chord the app knows: shown as typed";

/// A beat (chord) or a measure (key), in the source track's audio time.
#[derive(Clone, Debug, PartialEq)]
pub struct Unit {
    pub from: f64,
    pub to: f64,
    pub label: String,
    pub confidence: f32,
    /// Typed by the user.
    pub edited: bool,
    /// Starts a measure.
    pub bar: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LaneHarmony {
    pub chords: Vec<Unit>,
    pub keys: Vec<Unit>,
}

impl LaneHarmony {
    /// The analysed values with the user's edits over them. `bar_starts`: the beats starting a measure.
    pub fn new(beats: &[BeatHarmony], bar_starts: &[usize], edits: &Harmony) -> Self {
        let end = |i: usize| match beats.get(i + 1) {
            Some(next) => next.time_sec,
            None => beats[i].time_sec + if i > 0 { beats[i].time_sec - beats[i - 1].time_sec } else { 0.5 },
        };
        let mut out = Self::default();
        for (i, &first) in bar_starts.iter().enumerate().filter(|(_, &b)| b < beats.len()) {
            let next = bar_starts.get(i + 1).map_or(beats.len(), |&n| n.min(beats.len()));
            let span = (beats[first].time_sec, end(next.max(first + 1) - 1));
            let edit = edits.key_edit(span);
            let key = edit.unwrap_or(beats[first].key);
            let confidence = if edit.is_some() { 1.0 } else { beats[first].key_confidence };
            out.keys.push(Unit { from: span.0, to: span.1, label: key_label(key), confidence, edited: edit.is_some(), bar: true });
        }
        for (i, b) in beats.iter().enumerate() {
            let span = (b.time_sec, end(i));
            let key = out.keys.iter().rev().find(|k| k.from <= b.time_sec).and_then(|k| fretscribe_core::parse_key(&k.label)).unwrap_or(b.key);
            let edit = edits.chord_edit(span);
            let label = match edit {
                Some(text) => shown(text),
                None => b.chord.map_or_else(|| NO_CHORD.to_owned(), |c| chord_label(c, key)),
            };
            out.chords.push(Unit { from: span.0, to: span.1, label, confidence: if edit.is_some() { 1.0 } else { b.chord_confidence }, edited: edit.is_some(), bar: bar_starts.contains(&i) });
        }
        out
    }
}

/// A typed chord the app knows gets the usual capitals, so that it merges with the analysed ones.
fn shown(text: &str) -> String {
    match parse_chord(text) {
        Some(None) => NO_CHORD.to_owned(),
        Some(Some(_)) => {
            let mut chars = text.chars();
            chars.next().map(|c| c.to_ascii_uppercase()).into_iter().chain(chars).collect()
        }
        None => text.to_owned(),
    }
}

/// The units of each block.
pub fn blocks(units: &[Unit]) -> Vec<Range<usize>> {
    let mut start = 0;
    units
        .chunk_by(|a, b| a.label == b.label)
        .map(|run| {
            start += run.len();
            start - run.len()..start
        })
        .collect()
}

/// Left edge of a `width` wide label: in the visible part of its block, `None` when that is too narrow.
pub fn label_left(block: (f32, f32), visible: (f32, f32), width: f32) -> Option<f32> {
    let (left, right) = (block.0.max(visible.0), block.1.min(visible.1));
    (right - left >= width + 2.0 * PAD).then_some(left + PAD)
}

fn unit_at(units: &[Unit], sec: f64) -> Option<usize> {
    units.partition_point(|u| u.from <= sec).checked_sub(1).filter(|&i| sec < units[i].to)
}

/// An edge of a block, dragged to another unit boundary.
#[derive(Clone, Copy)]
struct Resize {
    /// Index of the unit the block on the right of the edge starts with.
    edge: usize,
}

/// A line `width_px` wide centred on `x` on the pixel grid, as the grid draws it: where a block starts
/// (`start`) or ends, leaving `margin_px` clear of the line.
fn edge_x(x: f32, width_px: f32, ppp: f32, margin_px: f32, start: bool) -> f32 {
    let left = (x * ppp - width_px / 2.0).round();
    if start {
        (left + width_px + margin_px) / ppp
    } else {
        (left - margin_px) / ppp
    }
}

/// A rounded block filled with a horizontal blend of `stops`; only the part inside `clip` is built.
fn gradient(painter: &egui::Painter, rect: Rect, radius: f32, clip: (f32, f32), stops: &[(f32, Color32)]) {
    let inset = |x: f32| {
        let d = (x - rect.left()).min(rect.right() - x).max(0.0);
        if d >= radius {
            0.0
        } else {
            radius - (radius * radius - (radius - d).powi(2)).sqrt()
        }
    };
    let color = |x: f32| {
        let i = stops.partition_point(|s| s.0 <= x);
        match (i.checked_sub(1).map(|j| &stops[j]), stops.get(i)) {
            (Some(a), Some(b)) => {
                let t = (x - a.0) / (b.0 - a.0);
                Color32::from(egui::Rgba::from(a.1) * (1.0 - t) + egui::Rgba::from(b.1) * t)
            }
            (Some(e), None) | (None, Some(e)) => e.1,
            (None, None) => Color32::TRANSPARENT,
        }
    };
    let corner = (0..=6).map(|k| radius * k as f32 / 6.0);
    let mut xs: Vec<f32> = corner.clone().flat_map(|k| [rect.left() + k, rect.right() - k]).chain(stops.iter().map(|s| s.0)).chain([clip.0, clip.1]).collect();
    xs.retain(|x| (rect.left()..=rect.right()).contains(x) && (clip.0..=clip.1).contains(x));
    xs.sort_by(f32::total_cmp);
    xs.dedup();
    let mut mesh = Mesh::default();
    for (i, &x) in xs.iter().enumerate() {
        let c = color(x);
        mesh.colored_vertex(pos2(x, rect.top() + inset(x)), c);
        mesh.colored_vertex(pos2(x, rect.bottom() - inset(x)), c);
        if i > 0 {
            let n = 2 * i as u32;
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n - 1, n + 1, n);
        }
    }
    painter.add(mesh);
}

/// What both rows of the strip share.
pub(super) struct Strip<'a> {
    pub view: &'a TimelineView,
    pub offset: f64,
    pub palette: &'a WaveformPalette,
    /// Shown but not edited (Edit measures mode).
    pub locked: bool,
}

/// The row being drawn.
struct Row<'a> {
    rect: Rect,
    units: &'a [Unit],
    keys: bool,
    id: egui::Id,
    view: &'a TimelineView,
    offset: f64,
}

impl Row<'_> {
    fn x(&self, sec: f64) -> f32 {
        self.rect.left() + self.view.sec_to_x(sec + self.offset)
    }
}

/// One row of the strip. `rect` starts at the timeline's left edge.
pub(super) fn row(ui: &mut Ui, rect: Rect, strip: &Strip, units: &[Unit], keys: bool, events: &mut Vec<TrackEvent>) {
    let Strip { view, offset, palette, locked } = *strip;
    let ctx = ui.ctx().clone();
    let ppp = ctx.pixels_per_point();
    let margin_px = (MARGIN * ppp).round().max(1.0);
    let id = ui.scope_id().with(("harmony", keys));
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, palette.background());
    let x = |sec: f64| rect.left() + view.sec_to_x(sec + offset);
    let response = ui.interact(rect, id, Sense::click());
    let sec_at = |p: egui::Pos2| view.x_to_sec(p.x - rect.left()) - offset;
    let all = blocks(units);
    let width = |i: usize| {
        if units.get(i).is_some_and(|u| u.bar) {
            2.0
        } else {
            1.0
        }
    };

    for block in &all {
        let (first, last) = (&units[block.start], &units[block.end - 1]);
        let area = Rect::from_min_max(
            pos2(edge_x(x(first.from), width(block.start), ppp, margin_px, true), rect.top() + margin_px / ppp),
            pos2(edge_x(x(last.to), width(block.end), ppp, margin_px, false), rect.bottom() - margin_px / ppp),
        );
        if area.right() < rect.left() || area.left() > rect.right() {
            continue;
        }
        let none = !keys && first.label == NO_CHORD;
        if !none {
            let stops: Vec<(f32, Color32)> = units[block.clone()].iter().map(|u| (x((u.from + u.to) / 2.0), palette.color(COLOR_RANGE.0 + (COLOR_RANGE.1 - COLOR_RANGE.0) * u.confidence))).collect();
            gradient(&painter, area, RADIUS.min(area.height() / 2.0).min(area.width() / 2.0).max(0.0), (rect.left(), rect.right()), &stops);
        }
        let edited = units[block.clone()].iter().any(|u| u.edited);
        let mut job = LayoutJob::default();
        let font = FontId::new(12.0, if edited { theme::medium() } else { egui::FontFamily::Proportional });
        job.append(
            &first.label,
            0.0,
            TextFormat { font_id: font, color: if edited { theme::accent() } else { Color32::WHITE }, italics: !keys && parse_chord(&first.label).is_none(), ..TextFormat::default() },
        );
        let galley = painter.layout_job(job);
        if let Some(left) = label_left((area.left(), area.right()), (rect.left(), rect.right()), galley.size().x) {
            let at = pos2(left, rect.center().y - galley.size().y / 2.0);
            // Readable on any fill.
            painter.rect_filled(Rect::from_min_size(at, galley.size()).expand2(vec2(2.0, 0.0)), 3.0, Color32::from_black_alpha(150));
            painter.galley(at, galley, Color32::WHITE);
        }
    }

    let popup = id.with("popup");
    if let Some(p) = response.interact_pointer_pos().filter(|_| !crate::kit::clicks_swallowed(&ctx)) {
        if response.double_clicked() && !locked {
            if let Some(i) = unit_at(units, sec_at(p)) {
                if !popups::is_open(&ctx, popup) {
                    popups::open(&ctx, popup);
                }
                ui.data_mut(|d| {
                    d.insert_temp(popup, (units[i].from, units[i].label.clone()));
                    d.insert_temp(popup.with("focus"), true);
                });
            }
            ctx.data_mut(|d| d.remove::<(f64, f64)>(id));
        } else if response.clicked() {
            // Seeks once it cannot be the first click of a double click.
            let now = ctx.input(|i| i.time);
            ctx.data_mut(|d| d.insert_temp(id, (now, sec_at(p) + offset)));
        }
    }
    if let Some((since, sec)) = ctx.data(|d| d.get_temp::<(f64, f64)>(id)) {
        let wait = since + ctx.options(|o| o.input_options.max_double_click_delay) - ctx.input(|i| i.time);
        if wait <= 0.0 {
            ctx.data_mut(|d| d.remove::<(f64, f64)>(id));
            events.push(TrackEvent::SeekRequested(sec));
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
        }
    }
    if let Some(u) = response.hover_pos().and_then(|p| unit_at(units, sec_at(p))).map(|i| &units[i]) {
        response.on_hover_ui_at_pointer(|ui| {
            ui.label(format!("{}  {:.0}%  at {:.2} s", u.label, u.confidence * 100.0, u.from + offset));
            if !keys && parse_chord(&u.label).is_none() {
                ui.label(UNKNOWN_TIP);
            }
        });
    }

    let row = Row { rect, units, keys, id, view, offset };
    if !locked {
        row.resize_edges(ui, &all, events);
        row.edit_popup(ui, popup, events);
    }
}

/// Excel-style: an edge dragged right gives the units it passes the value on its left, dragged left
/// the value on its right.
impl Row<'_> {
    fn resize_edges(&self, ui: &mut Ui, all: &[Range<usize>], events: &mut Vec<TrackEvent>) {
        let Row { rect, units, keys, id, .. } = *self;
        let x = |sec| self.x(sec);
        let ctx = ui.ctx().clone();
        let key = id.with("resize");
        if ctx.data(|d| d.get_temp::<Resize>(key)).is_some() && kit::drag_cancelled(&ctx, PointerButton::Primary) {
            ctx.data_mut(|d| d.remove::<Resize>(key));
        }
        for block in all.iter().skip(1) {
            let edge = block.start;
            let at = x(units[edge].from);
            let grab = Rect::from_center_size(pos2(at, rect.center().y), vec2(EDGE_GRAB, rect.height())).intersect(rect);
            if grab.width() <= 0.0 {
                continue;
            }
            let r = ui.interact(grab, id.with(("edge", edge)), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
            if r.drag_started_by(PointerButton::Primary) {
                ctx.data_mut(|d| d.insert_temp(key, Resize { edge }));
            }
            let Some(drag) = ctx.data(|d| d.get_temp::<Resize>(key)).filter(|d| d.edge == edge) else {
                continue;
            };
            let Some(pointer) = ctx.pointer_latest_pos() else {
                continue;
            };
            // Boundary `k` is where unit `k` starts; the last one is the end of the row.
            let boundary = |k: usize| x(units.get(k).map_or_else(|| units[k - 1].to, |u| u.from));
            let target = (1..=units.len()).min_by(|&a, &b| (boundary(a) - pointer.x).abs().total_cmp(&(boundary(b) - pointer.x).abs())).unwrap_or(edge);
            let (lo, hi) = (drag.edge.min(target), drag.edge.max(target));
            let painter = ui.painter_at(rect);
            if lo != hi {
                let changed = Rect::from_x_y_ranges(boundary(lo)..=boundary(hi), rect.y_range());
                painter.rect_filled(changed, 0.0, theme::accent().gamma_multiply(0.25));
            }
            painter.vline(boundary(target), rect.y_range(), Stroke::new(2.0_f32, theme::accent()));
            if r.drag_stopped() {
                ctx.data_mut(|d| d.remove::<Resize>(key));
                if lo != hi {
                    let source = if target > edge { &units[edge - 1] } else { &units[edge] };
                    events.push(TrackEvent::HarmonyEdit { keys, spans: units[lo..hi].iter().map(|u| (u.from, u.to)).collect(), text: source.label.clone() });
                }
            }
        }
    }

    /// The popup of a double-click: the value of the unit, typed, for it or for the identical ones after it.
    fn edit_popup(&self, ui: &mut Ui, popup: egui::Id, events: &mut Vec<TrackEvent>) {
        let Row { rect, units, keys, .. } = *self;
        let x = |sec| self.x(sec);
        let ctx = ui.ctx().clone();
        let Some((from, mut text)) = ctx.data(|d| d.get_temp::<(f64, String)>(popup)).filter(|_| popups::is_open(&ctx, popup)) else {
            return;
        };
        let Some(i) = units.iter().position(|u| u.from == from) else {
            popups::close(&ctx, popup);
            return;
        };
        let cell = Rect::from_x_y_ranges(x(units[i].from)..=x(units[i].to), rect.y_range());
        let anchor = ui.interact(cell, popup.with("anchor"), Sense::hover());
        let following = units[i + 1..].iter().take_while(|u| u.label == units[i].label).count();
        let same = units.iter().filter(|u| u.label == units[i].label).count();
        let valid = !keys || text.trim().is_empty() || fretscribe_core::parse_key(&text).is_some();
        let (noun, title) = if keys { ("measure", "Key") } else { ("beat", "Chord") };
        popups::popover(ui, popup, &anchor, false, title, POPUP_W, |ui| {
            // Read before the text field sees the keys.
            let every = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Keyboard::Enter));
            let all = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Keyboard::Enter));
            let one = ui.input(|i| i.key_pressed(Keyboard::Enter));
            let escape = ui.input(|i| i.key_pressed(Keyboard::Escape));
            let mut apply = (valid && (one || all || every)).then_some(if every {
                Scope::Every
            } else if all {
                Scope::Following
            } else {
                Scope::One
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let opts = kit::FieldOpts {
                    width: POPUP_W - 3.0 * (APPLY + 6.0),
                    height: APPLY,
                    invalid: !valid,
                    left: 10,
                    right: 10,
                    commit: &|_| None,
                    tip: if keys { "A key: C, Am or A minor. Empty: the analysed one" } else { "Any text. Empty: the analysed chord" },
                    placeholder: "",
                };
                let edit = kit::text_field(ui, opts, |_| {}, &mut text, |_| {});
                // Repeated until it sticks: the popup's first (sizing) frame cannot take the focus.
                if ui.data(|d| d.get_temp::<bool>(popup.with("focus"))).unwrap_or(false) {
                    if edit.has_focus() {
                        ui.data_mut(|d| d.remove::<bool>(popup.with("focus")));
                    }
                    edit.request_focus();
                    let mut state = egui::TextEdit::load_state(ui.ctx(), edit.id).unwrap_or_default();
                    let end = egui::text::CCursor::new(text.chars().count());
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), end)));
                    state.store(ui.ctx(), edit.id);
                }
                ui.add_enabled_ui(valid, |ui| {
                    if kit::filled_button(ui, "check", "Apply (Enter)", vec2(APPLY, APPLY), 16.0, 8).clicked() {
                        apply = Some(Scope::One);
                    }
                    for (icon, tip, scope) in [
                        ("apply-following", format!("Apply to the following identical {noun}s (Ctrl+Enter)"), Scope::Following),
                        ("apply-all", format!("Apply to all identical {noun}s (Ctrl+Shift+Enter)"), Scope::Every),
                    ] {
                        let button = kit::ibtn_sized(ui, icon, &tip, false, egui::Vec2::splat(APPLY), 16.0);
                        ui.painter().rect_stroke(button.rect, egui::CornerRadius::same(8), Stroke::new(1.0_f32, theme::BORDER_STRONG), egui::StrokeKind::Inside);
                        if button.clicked() {
                            apply = Some(scope);
                        }
                    }
                });
            });
            let plural = |n: usize| if n == 1 { "" } else { "s" };
            kit::hint(ui, &format!("{following} following identical {noun}{}, {same} in all", plural(following)));
            if let Some(scope) = apply {
                let spans = match scope {
                    Scope::One => units[i..=i].iter().map(|u| (u.from, u.to)).collect(),
                    Scope::Following => units[i..=i + following].iter().map(|u| (u.from, u.to)).collect(),
                    Scope::Every => units.iter().filter(|u| u.label == units[i].label).map(|u| (u.from, u.to)).collect(),
                };
                events.push(TrackEvent::HarmonyEdit { keys, spans, text: text.clone() });
            }
            ui.data_mut(|d| {
                d.insert_temp(popup, (from, text.clone()));
                d.remove::<bool>(kit::uid(kit::KEY_USED));
            });
            if escape || apply.is_some() {
                popups::close(ui.ctx(), popup);
                ui.input_mut(|i| {
                    i.consume_key(Modifiers::NONE, Keyboard::Escape);
                    i.consume_key(Modifiers::NONE, Keyboard::Enter);
                });
            }
        });
    }
}

/// How far a typed chord or key goes: this unit, the identical ones after it, or every identical one.
#[derive(Clone, Copy)]
enum Scope {
    One,
    Following,
    Every,
}

#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/ui/tracks/harmony.rs"]
mod tests;
