//! The chord and key strip of the source lane: successive equal values are one block.

use std::ops::Range;

use egui::{pos2, text::LayoutJob, vec2, Color32, FontId, Key as Keyboard, Mesh, Modifiers, Rect, Sense, TextEdit, TextFormat, Ui};
use fretscribe_analysis::harmony::BeatHarmony;
use fretscribe_core::{chord_label, key_label, parse_chord, Harmony, NO_CHORD};

use super::events::TrackEvent;
use crate::overview::WaveformPalette;
use crate::theme;
use crate::view::TimelineView;

const PAD: f32 = 4.0;
/// Around every block, so twice as much between two.
const MARGIN: f32 = 1.5;
const RADIUS: f32 = 3.0;
/// The part of the palette used, from 0% to 100% confidence: its top end is too bright.
const COLOR_RANGE: (f32, f32) = (0.2, 0.5);
const EDITOR_WIDTH: f32 = 90.0;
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
            out.keys.push(Unit { from: span.0, to: span.1, label: key_label(key), confidence, edited: edit.is_some() });
        }
        for (i, b) in beats.iter().enumerate() {
            let span = (b.time_sec, end(i));
            let key = out.keys.iter().rev().find(|k| k.from <= b.time_sec).and_then(|k| fretscribe_core::parse_key(&k.label)).unwrap_or(b.key);
            let edit = edits.chord_edit(span);
            let label = match edit {
                Some(text) => shown(text),
                None => b.chord.map_or_else(|| NO_CHORD.to_owned(), |c| chord_label(c, key)),
            };
            out.chords.push(Unit { from: span.0, to: span.1, label, confidence: if edit.is_some() { 1.0 } else { b.chord_confidence }, edited: edit.is_some() });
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

#[derive(Clone)]
struct Editing {
    /// Start of the edited unit.
    from: f64,
    text: String,
    fresh: bool,
}

/// A rounded block filled with a horizontal blend of `stops`; only the part inside `clip` is built.
fn gradient(painter: &egui::Painter, rect: Rect, radius: f32, clip: (f32, f32), stops: &[(f32, Color32)]) {
    let inset = |x: f32| {
        let d = (x - rect.left()).min(rect.right() - x).max(0.0);
        if d >= radius { 0.0 } else { radius - (radius * radius - (radius - d).powi(2)).sqrt() }
    };
    let color = |x: f32| {
        let i = stops.partition_point(|s| s.0 <= x);
        match (i.checked_sub(1).map(|j| &stops[j]), stops.get(i)) {
            (Some(a), Some(b)) => {
                let t = (x - a.0) / (b.0 - a.0);
                Color32::from(egui::Rgba::from(a.1) * (1.0 - t) + egui::Rgba::from(b.1) * t)
            },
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
}

/// One row of the strip. `rect` starts at the timeline's left edge.
pub(super) fn row(ui: &mut Ui, rect: Rect, strip: &Strip, units: &[Unit], keys: bool, events: &mut Vec<TrackEvent>) {
    let Strip { view, offset, palette } = *strip;
    let id = ui.scope_id().with(("harmony", keys));
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, palette.background());
    let x = |sec: f64| rect.left() + view.sec_to_x(sec + offset);
    let response = ui.interact(rect, id, Sense::click());
    let sec_at = |p: egui::Pos2| view.x_to_sec(p.x - rect.left()) - offset;

    for block in blocks(units) {
        let (first, last) = (&units[block.start], &units[block.end - 1]);
        let full = Rect::from_x_y_ranges(x(first.from)..=x(last.to), rect.y_range());
        // Space between blocks, like the harmony demo's.
        let area = full.shrink(MARGIN);
        if area.right() < rect.left() || area.left() > rect.right() {
            continue;
        }
        let none = !keys && first.label == NO_CHORD;
        if !none {
            let stops: Vec<(f32, Color32)> = units[block.clone()].iter().map(|u| (x((u.from + u.to) / 2.0), palette.color(COLOR_RANGE.0 + (COLOR_RANGE.1 - COLOR_RANGE.0) * u.confidence))).collect();
            gradient(&painter, area, RADIUS.min(area.height() / 2.0).min(area.width() / 2.0).max(0.0), (rect.left(), rect.right()), &stops);
        }
        let edited = units[block].iter().any(|u| u.edited);
        let mut job = LayoutJob::default();
        let font = FontId::new(12.0, if edited { theme::medium() } else { egui::FontFamily::Proportional });
        job.append(&first.label, 0.0, TextFormat { font_id: font, color: Color32::WHITE, italics: !keys && parse_chord(&first.label).is_none(), ..TextFormat::default() });
        let galley = painter.layout_job(job);
        if let Some(left) = label_left((area.left(), area.right()), (rect.left(), rect.right()), galley.size().x) {
            let at = pos2(left, rect.center().y - galley.size().y / 2.0);
            // Readable on any fill.
            painter.rect_filled(Rect::from_min_size(at, galley.size()).expand2(vec2(2.0, 0.0)), 3.0, Color32::from_black_alpha(150));
            painter.galley(at, galley, Color32::WHITE);
        }
    }

    if let Some(p) = response.interact_pointer_pos().filter(|_| !crate::kit::clicks_swallowed(ui.ctx())) {
        if response.double_clicked() {
            if let Some(i) = unit_at(units, sec_at(p)) {
                ui.data_mut(|d| d.insert_temp(id, Editing { from: units[i].from, text: units[i].label.clone(), fresh: true }));
            }
        } else if response.clicked() {
            events.push(TrackEvent::SeekRequested(sec_at(p) + offset));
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

    let Some(mut editing) = ui.data(|d| d.get_temp::<Editing>(id)) else { return };
    let Some(i) = units.iter().position(|u| u.from == editing.from) else {
        ui.data_mut(|d| d.remove::<Editing>(id));
        return;
    };
    let edit_id = id.with("edit");
    // Before the field reads it: Ctrl+Enter also sets the measures that follow with the same key.
    let following = ui.memory(|m| m.has_focus(edit_id)) && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Keyboard::Enter));
    let at = Rect::from_x_y_ranges(x(units[i].from)..=x(units[i].to).max(x(units[i].from) + EDITOR_WIDTH), rect.y_range());
    let response = ui.put(at, TextEdit::singleline(&mut editing.text).id(edit_id));
    if std::mem::take(&mut editing.fresh) {
        response.request_focus();
    }
    if following || response.lost_focus() {
        ui.data_mut(|d| d.remove::<Editing>(id));
        if following || ui.input(|i| i.key_pressed(Keyboard::Enter)) {
            let run = if following && keys { units[i..].iter().take_while(|u| u.label == units[i].label).count() } else { 1 };
            let spans = units[i..i + run].iter().map(|u| (u.from, u.to)).collect();
            events.push(TrackEvent::HarmonyEdit { keys, spans, text: editing.text });
        }
    } else {
        ui.data_mut(|d| d.insert_temp(id, editing));
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/ui/tracks/harmony.rs"]
mod tests;
