//! Repeats on the timeline: bar lines, signs, endings, greyed copies, and the
//! ids and pointer times of the expanded project the views draw.

use egui::{pos2, Align2, Color32, Painter, Rect, Stroke};
use fretscribe_core::repeat::{self, pass_label, Expanded, Section};
use fretscribe_core::{Measure, TempoMap};

use crate::grid::LineBatch;
use crate::view::TimelineView;
use crate::{kit, theme};

const WASH: Color32 = Color32::from_rgba_premultiplied(8, 9, 12, 115);
/// Distance of the thin line from a bar line, and of the dots from it.
const GAP: f32 = 5.0;
const DOTS_X: f32 = 11.0;
const DOT_R: f32 = 2.5;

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

/// Ending brackets at `y`, over the measures that do not play on every pass.
pub fn paint_endings(p: &Painter, map: &TempoMap, view: &TimelineView, rect: Rect, y: f32) {
    let measures = map.measures();
    for s in repeat::sections(measures) {
        for (a, b, label) in endings(measures, &s) {
            let (x0, x1) = span(map, view, rect, a, b);
            let stroke = Stroke::new(1.5, theme::TEXT);
            let (x0, x1, h) = (x0 + 2.0, x1 - 2.0, 12.0);
            p.hline(x0..=x1, y, stroke);
            p.vline(x0, y..=y + h, stroke);
            p.text(pos2(x0 + 5.0, y + 2.0), Align2::LEFT_TOP, format!("{label}."), kit::medium13(), theme::TEXT);
        }
    }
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

/// Repeat bars over the usual bar lines: a thin line beside each, in the highlight colour inside the first pass
/// and white outside it.
pub fn paint_bars(p: &Painter, map: &TempoMap, view: &TimelineView, rect: Rect) {
    let measures = map.measures();
    let color = |pass: u8| if pass == 1 { theme::accent() } else { theme::TEXT };
    // Centred on a pixel and with odd widths, so both sides of a bar are evenly spaced; the middle line is wider than the plain bar line (2px) under it, which it hides whatever the rounding.
    let ppp = p.ctx().pixels_per_point();
    let mut batch = LineBatch::new(ppp);
    let gap = (GAP * ppp).round();
    let mut line = |x: f32, d: f32, width_px: f32, pass: u8| batch.solid(((x * ppp).floor() + 0.5 + d) / ppp, rect.top(), rect.bottom(), width_px, color(pass));
    for s in repeat::sections(measures) {
        let passes = runs(&s, |i| measures[i].repeat_pass);
        for (k, &(a, b, pass)) in passes.iter().enumerate() {
            let (x0, x1) = span(map, view, rect, a, b);
            if k == 0 {
                line(x0, 0.0, 3.0, pass);
                line(x0, gap, 1.0, pass);
            }
            line(x1, 0.0, 3.0, pass);
            line(x1, -gap, 1.0, pass);
            if let Some(next) = passes.get(k + 1) {
                line(x1, gap, 1.0, next.2);
            }
        }
    }
    p.add(batch.into_shape());
}

/// The two dots of the repeat signs, centred on a staff or tab whose lines run from `top` to `bottom`, and "xN" above.
pub fn paint_signs(p: &Painter, map: &TempoMap, view: &TimelineView, rect: Rect, (top, bottom): (f32, f32)) {
    let measures = map.measures();
    let (mid, d) = ((top + bottom) / 2.0, (bottom - top) / 8.0);
    for s in repeat::sections(measures) {
        let first_end = runs(&s, |i| measures[i].repeat_pass)[0].1;
        let (x0, x1) = span(map, view, rect, s.start, first_end);
        for x in [x0 + DOTS_X, x1 - DOTS_X] {
            for y in [mid - d, mid + d] {
                p.circle_filled(pos2(x, y), DOT_R, theme::accent());
            }
        }
        if s.plays > 2 {
            p.text(pos2(x1 - 4.0, top - 2.0), Align2::RIGHT_BOTTOM, format!("x{}", s.plays), kit::medium13(), theme::TEXT);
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
