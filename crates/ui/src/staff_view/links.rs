//! Slides (straight line), bends (curved arrow with its amount) and hammer-on / pull-off slurs
//! between the two linked notes. A bend or slide runs from the source note's head to the start of the
//! destination note; a chain is the consecutive links, so bend + release is an up arrow and a down arrow.

use egui::{pos2, Align2, Color32, FontFamily, FontId, Pos2, Shape};
use fretscribe_notation::staff::{BendSpan, LinkKind, StaffLayout, StaffLink};

use super::{Paint, MIN_CURVE_W};

#[derive(Clone, Copy)]
struct Anchor {
    x: f32,
    y: f32,
    up: bool,
}

fn head(p: &Paint, layout: &StaffLayout, id: u64, last: bool) -> Option<Anchor> {
    let r = layout.note_ref(id)?;
    let e = &layout.events[if last { r.last } else { r.first }];
    let n = e.notes.iter().find(|n| n.id == id)?;
    Some(Anchor { x: p.px(e.x_sec), y: p.py(n.step), up: e.stem_up })
}

pub(super) fn arrow_head(p: &Paint, tip: Pos2, up: bool, color: Color32) {
    let (w, h) = (0.35 * p.s, 0.8 * p.s);
    let dir = if up { 1.0 } else { -1.0 };
    p.p.add(Shape::convex_polygon(vec![tip, pos2(tip.x - w, tip.y + dir * h), pos2(tip.x + w, tip.y + dir * h)], color, egui::Stroke::NONE));
}

pub(super) fn label(p: &Paint, at: Pos2, text: &str, color: Color32) {
    p.p.text(at, Align2::CENTER_BOTTOM, text, FontId::new(p.s * 1.5, FontFamily::Proportional), color);
}

/// The slur under the stems' side of two heads: its end points and direction (1 below, -1 above).
fn slur(p: &Paint, from: Anchor, to: Anchor, hw: f32, color: Color32) -> (Pos2, Pos2, f32) {
    let sign = if from.up { 1.0 } else { -1.0 };
    let off = sign * 0.9 * p.s;
    let a = pos2(from.x + hw / 2.0, from.y + off);
    let b = pos2(to.x + hw / 2.0, to.y + off);
    p.arc(a, b, sign * 1.1 * p.s, 1.1, color);
    (a, b, sign)
}

fn draw_one(p: &Paint, layout: &StaffLayout, link: &StaffLink, color: Color32) {
    let hw = p.head_w(1.0);
    let (Some(from), Some(to)) = (head(p, layout, link.from, false), head(p, layout, link.to, true)) else { return };
    let to_first = head(p, layout, link.to, false).unwrap_or(to);
    let from_last = head(p, layout, link.from, true).unwrap_or(from);
    match link.kind {
        LinkKind::Slide | LinkKind::ShiftSlide => {
            p.line(pos2(from.x + hw + 0.3 * p.s, from.y), pos2(to_first.x - 0.3 * p.s, to_first.y), 0.12, color);
            if link.kind == LinkKind::Slide {
                slur(p, from_last, to_first, hw, color);
            }
        }
        LinkKind::Bend => {
            let a = pos2(from.x + hw + 0.3 * p.s, from.y);
            let b = pos2(to_first.x - 0.3 * p.s, to.y);
            bend(p, a, b, to.y < from.y, link.label.as_deref(), color);
        }
        LinkKind::Tied => {
            slur(p, from_last, to_first, hw, color);
        }
        LinkKind::HammerOn | LinkKind::PullOff => {
            let (a, b, sign) = slur(p, from_last, to_first, hw, color);
            let below = sign > 0.0;
            if b.x - a.x < MIN_CURVE_W {
                return;
            }
            let text = if link.kind == LinkKind::HammerOn { "H" } else { "P" };
            let at = pos2((a.x + b.x) / 2.0, (a.y + b.y) / 2.0 + sign * 1.1 * p.s);
            let align = if below { Align2::CENTER_TOP } else { Align2::CENTER_BOTTOM };
            p.p.text(at, align, text, FontId::new(p.s * 1.4, FontFamily::Proportional), color);
        }
    }
}

/// A bend's curved arrow from `a` to `b` with its amount.
fn bend(p: &Paint, a: Pos2, b: Pos2, up: bool, text: Option<&str>, color: Color32) {
    if b.x - a.x < MIN_CURVE_W {
        return;
    }
    p.bezier(a, pos2(b.x, a.y), b, 1.3, color);
    arrow_head(p, b, up, color);
    if let Some(text) = text {
        label(p, pos2(b.x, b.y - 0.9 * p.s), text, color);
    }
}

/// A bend whose landing note was merged into its note: an arrow that leaves the head and ends where the note does.
fn draw_bend(p: &Paint, layout: &StaffLayout, id: u64, span: &BendSpan, color: Color32) {
    let (Some(from), Some(r)) = (head(p, layout, id, false), layout.note_ref(id)) else { return };
    let a = pos2(from.x + p.head_w(1.0) + 0.3 * p.s, from.y);
    let up = span.semis > 0;
    let b = pos2(p.px(layout.events[r.last].x_end_sec) - 0.3 * p.s, from.y + if up { -2.5 } else { 2.5 } * p.s);
    bend(p, a, b, up, span.label.as_deref(), color);
}

pub(super) fn draw(p: &Paint, layout: &StaffLayout, selected: &[u64]) {
    let clip = p.p.clip_rect();
    let x_of = |id, last| {
        layout
            .note_ref(id)
            .map(|r| {
                let e = &layout.events[if last { r.last } else { r.first }];
                if last {
                    e.x_end_sec
                } else {
                    e.x_sec
                }
            })
            .map(|s| p.px(s))
    };
    for link in &layout.links {
        // Links entirely left or right of the visible area are not laid out.
        if x_of(link.to, true).is_some_and(|x| x + 4.0 * p.s < clip.left()) || x_of(link.from, false).is_some_and(|x| x - 4.0 * p.s > clip.right()) {
            continue;
        }
        let sel = selected.contains(&link.from) || selected.contains(&link.to);
        draw_one(p, layout, link, if sel { p.style.selected } else { p.style.ink });
    }
    for (id, span) in &layout.bends {
        draw_bend(p, layout, *id, span, if selected.contains(id) { p.style.selected } else { p.style.ink });
    }
}
