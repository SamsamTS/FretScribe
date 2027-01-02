//! Copied measures on the timeline: greyed copies, their outline, and the
//! ids and pointer times of the expanded project the views draw.

use egui::{pos2, Color32, Painter, Rect, Stroke};
use fretscribe_core::repeat::{self, Expanded};
use fretscribe_core::{joins, Project, TempoMap};

use crate::spectro::GhostShape;
use crate::theme;
use crate::view::TimelineView;

const EPS: f64 = 1e-6;
const WASH: Color32 = Color32::from_rgba_premultiplied(8, 9, 12, 115);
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

/// Shows a previewed note that runs over a boundary as the tied pieces it will be split into.
pub fn split_ghost(ghost: &mut GhostShape, project: &Project, map: &TempoMap) {
    let cuts: Vec<f64> = joins::boundaries(project, map).into_iter().map(|(i, _)| map.measure_start_sec(i)).collect();
    for first in 0..ghost.glyphs.len() {
        if ghost.glyphs[first].link_to.is_some() {
            continue;
        }
        let mut last = first;
        let end = ghost.glyphs[first].end_sec;
        for &cut in &cuts {
            if cut <= ghost.glyphs[last].start_sec + EPS || cut >= end - EPS {
                continue;
            }
            let mut tail = ghost.glyphs[last];
            (tail.start_sec, tail.legato_from) = (cut, Some(last));
            ghost.glyphs[last].end_sec = cut;
            last = ghost.glyphs.len();
            ghost.glyphs.push(tail);
        }
    }
}

/// The x range of measures `first..=last` in `rect`, whose left edge is the timeline's.
fn span(map: &TempoMap, view: &TimelineView, rect: Rect, first: usize, last: usize) -> (f32, f32) {
    let end = map.pos_to_sec(fretscribe_core::TimePos::new(map.measures()[last].id, map.measure_ticks(last)));
    (rect.left() + view.sec_to_x(map.measure_start_sec(first)), rect.left() + view.sec_to_x(end))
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
