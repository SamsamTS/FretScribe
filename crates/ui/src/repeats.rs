//! Repeats on the timeline: the pass and ending lanes, bar lines and signs, greyed copies, and the
//! ids and pointer times of the expanded project the views draw.

use egui::{pos2, Align2, Color32, FontFamily, FontId, Painter, Rect, Stroke};
use fretscribe_core::repeat::{self, pass_label, Expanded, Section};
use fretscribe_core::{Measure, TempoMap};

use crate::view::TimelineView;
use crate::{kit, theme};

/// Height of the two lanes above the measure header.
pub const LANES_H: f32 = 36.0;
const LANE_H: f32 = LANES_H / 2.0;
const WASH: Color32 = Color32::from_rgba_premultiplied(8, 9, 12, 115);
/// Amber for odd passes, blue for even ones.
const TINT: [Color32; 2] = [Color32::from_rgba_premultiplied(11, 16, 24, 26), Color32::from_rgba_premultiplied(24, 17, 6, 26)];

/// `ids` and the ids of their copies.
pub fn with_copies(ids: &[u64], e: &Expanded) -> Vec<u64> {
    let mut out = ids.to_vec();
    out.extend(e.origin.iter().filter(|(_, o)| ids.contains(o)).map(|(&c, _)| c));
    out
}

/// The source note of `id`.
pub fn source_id(e: Option<&Expanded>, id: u64) -> u64 {
    e.and_then(|e| e.origin.get(&id).copied()).unwrap_or(id)
}

/// The x range of measures `first..=last` in `rect`, whose left edge is the timeline's.
fn span(map: &TempoMap, view: &TimelineView, rect: Rect, first: usize, last: usize) -> (f32, f32) {
    let end = map.pos_to_sec(fretscribe_core::TimePos::new(map.measures()[last].id, map.measure_ticks(last)));
    (rect.left() + view.sec_to_x(map.measure_start_sec(first)), rect.left() + view.sec_to_x(end))
}

/// Runs of consecutive measures of `s` with the same `key`, as `(first, last, key)`.
pub fn runs<K: PartialEq>(s: &Section, key: impl Fn(usize) -> K) -> Vec<(usize, usize, K)> {
    let mut out: Vec<(usize, usize, K)> = Vec::new();
    for i in s.start..=s.end {
        let k = key(i);
        match out.last_mut() {
            Some(run) if run.2 == k => run.1 = i,
            _ => out.push((i, i, k)),
        }
    }
    out
}

/// The pass list of the measures that do not play on every pass, per run.
pub fn endings(measures: &[Measure], s: &Section) -> Vec<(usize, usize, String)> {
    let sets = repeat::passes(measures);
    let label = |i: usize| (measures[i].repeat_pass, if sets[i].len() < usize::from(s.plays) { pass_label(&sets[i]) } else { String::new() });
    runs(s, label).into_iter().filter(|r| !r.2 .1.is_empty()).map(|(a, b, (_, l))| (a, b, l)).collect()
}

/// The two lanes over each section.
pub fn paint_lanes(p: &Painter, map: &TempoMap, view: &TimelineView, rect: Rect) {
    let measures = map.measures();
    for s in repeat::sections(measures) {
        for (a, b, pass) in runs(&s, |i| measures[i].repeat_pass) {
            let (x0, x1) = span(map, view, rect, a, b);
            let lane = Rect::from_min_max(pos2(x0, rect.top()), pos2(x1, rect.top() + LANE_H));
            p.rect_filled(lane, 0.0, TINT[usize::from(pass % 2)]);
            p.with_clip_rect(lane.intersect(p.clip_rect())).text(pos2(x0.max(rect.left()) + 8.0, lane.center().y), Align2::LEFT_CENTER, format!("Repeat {pass} / {}", s.plays), kit::medium13(), theme::HINT);
        }
        for (a, b, label) in endings(measures, &s) {
            let (x0, x1) = span(map, view, rect, a, b);
            bracket(p, (x0 + 2.0, x1 - 2.0), rect.top() + LANE_H + 3.0, LANE_H - 3.0, &label);
        }
    }
}

fn bracket(p: &Painter, (x0, x1): (f32, f32), y: f32, h: f32, label: &str) {
    let stroke = Stroke::new(1.5, theme::accent());
    p.hline(x0..=x1, y, stroke);
    p.vline(x0, y..=y + h, stroke);
    p.vline(x1, y..=y + h * 0.6, stroke);
    p.text(pos2(x0 + 5.0, y + 2.0), Align2::LEFT_TOP, format!("{label}."), kit::medium13(), theme::accent());
}

/// Greys the copies over `rect`.
pub fn wash(p: &Painter, map: &TempoMap, view: &TimelineView, rect: Rect) {
    for (i, m) in map.measures().iter().enumerate() {
        if m.repeat_of.is_some() {
            let (x0, x1) = span(map, view, rect, i, i);
            p.rect_filled(Rect::from_min_max(pos2(x0, rect.top()), pos2(x1, rect.bottom())), 0.0, WASH);
        }
    }
}

/// Double bars: accent around each first pass, white at the end of the later ones.
pub fn paint_bars(p: &Painter, map: &TempoMap, view: &TimelineView, rect: Rect) {
    let measures = map.measures();
    for s in repeat::sections(measures) {
        for (a, b, pass) in runs(&s, |i| measures[i].repeat_pass) {
            let (x0, x1) = span(map, view, rect, a, b);
            let color = if pass == 1 { theme::accent() } else { theme::TEXT };
            let mut double = |x: f32, inward: f32| {
                for offset in [0.0, 4.0] {
                    p.vline(x + inward * (offset + 1.0), rect.y_range(), Stroke::new(1.5, color));
                }
            };
            if pass == 1 {
                double(x0, 1.0);
            }
            double(x1, -1.0);
        }
    }
}

/// Repeat signs, "xN" and ending brackets on a staff or tab whose lines run from `top` to `bottom`.
pub fn paint_signs(p: &Painter, map: &TempoMap, view: &TimelineView, rect: Rect, (top, bottom): (f32, f32)) {
    let measures = map.measures();
    let font = FontId::new(bottom - top, FontFamily::Name(crate::staff_view::FONT_NAME.into()));
    for s in repeat::sections(measures) {
        let first_end = runs(&s, |i| measures[i].repeat_pass)[0].1;
        let (x0, x1) = span(map, view, rect, s.start, first_end);
        // Bravura repeatLeft / repeatRight, whose origin is the bottom line.
        p.text(pos2(x0, bottom), Align2::LEFT_CENTER, "\u{e040}", font.clone(), theme::accent());
        p.text(pos2(x1, bottom), Align2::RIGHT_CENTER, "\u{e041}", font.clone(), theme::accent());
        if s.plays > 2 {
            p.text(pos2(x1, top - 2.0), Align2::RIGHT_BOTTOM, format!("x{}", s.plays), kit::medium13(), theme::TEXT);
        }
        for (a, b, label) in endings(measures, &s) {
            let (x0, x1) = span(map, view, rect, a, b);
            bracket(p, (x0 + 2.0, x1 - 2.0), top - 16.0, 12.0, &label);
        }
    }
}

/// Outlines every occurrence of each of the measures `of` (indices) that has copies.
pub fn outline(p: &Painter, map: &TempoMap, view: &TimelineView, rect: Rect, of: &[usize], alpha: f32) {
    let measures = map.measures();
    for &index in of {
        let src = repeat::source(measures, index);
        if !measures.iter().any(|m| m.repeat_of == Some(measures[src].id)) {
            continue;
        }
        for (i, m) in measures.iter().enumerate() {
            if i == src || m.repeat_of == Some(measures[src].id) {
                let (x0, x1) = span(map, view, rect, i, i);
                let area = Rect::from_min_max(pos2(x0, rect.top()), pos2(x1, rect.bottom())).shrink(1.0);
                p.rect_stroke(area, 2.0, Stroke::new(1.0, theme::accent().gamma_multiply(alpha)), egui::StrokeKind::Inside);
            }
        }
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/ui/repeats.rs"]
mod tests;
