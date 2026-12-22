//! Painting of the tab: fret numbers, slides, bends, hammer-ons / pull-offs and the optional rhythm stems.
//! Links are read from the note fields (one pass), so drawing never calls the O(n) `Project` lookups.

use std::collections::{HashMap, HashSet};

use egui::{epaint::QuadraticBezierShape, pos2, vec2, Align2, Color32, FontFamily, FontId, Painter, Pos2, Rect, Shape, Stroke};
use fretscribe_core::{GraceKind, GraceNote, Legato, LinkType, Note, NoteTimes, Project, Technique};
use fretscribe_notation::staff::{bend_label, StaffLayout};

use super::{Geo, TabStyle, FLASH_SEC};
use crate::note_grid::harmonic_tag;
use crate::view::TimelineView;

const GRACE_SCALE: f32 = 0.7;

pub(super) struct Link {
    pub from: u64,
    pub to: u64,
    pub kind: LinkType,
}

pub(super) fn links(notes: &[Note]) -> Vec<Link> {
    let mut out = Vec::new();
    for n in notes {
        if let Some(to) = n.link_to {
            let kind = match n.technique {
                Some(Technique::Bend) => LinkType::Bend,
                Some(Technique::Tie) => LinkType::Tied,
                Some(Technique::ShiftSlide) => LinkType::ShiftSlide,
                _ => LinkType::Slide,
            };
            out.push(Link { from: n.id, to, kind });
        }
        if let Some(l) = n.legato {
            out.push(Link { from: l.from, to: n.id, kind: LinkType::Legato });
        }
    }
    out
}

pub(super) struct Ctx<'a> {
    pub p: &'a Painter,
    pub geo: &'a Geo<'a>,
    pub view: &'a TimelineView,
    pub st: &'a TabStyle,
    pub project: &'a Project,
    pub times: &'a NoteTimes,
    pub selected: &'a [u64],
    pub now: f64,
    pub width: f32,
}

impl Ctx<'_> {
    fn font(&self, scale: f32) -> FontId {
        FontId::new(self.st.font * scale, FontFamily::Proportional)
    }

    fn text_width(&self, text: &str, scale: f32) -> f32 {
        self.p.layout_no_wrap(text.to_owned(), self.font(scale), Color32::WHITE).size().x
    }

    /// Number centred on `at`, on a background patch that masks the line behind it.
    pub(crate) fn number(&self, at: Pos2, text: &str, scale: f32, color: Color32, halo: Option<Color32>) -> Rect {
        let galley = self.p.layout_no_wrap(text.to_owned(), self.font(scale), color);
        let rect = Rect::from_center_size(at, galley.size());
        if let Some(halo) = halo {
            self.p.rect_filled(rect.expand(3.0), 3.0, halo);
        }
        self.p.rect_filled(rect.expand2(vec2(1.5, 0.0)), 0.0, self.st.background);
        self.p.galley(rect.min, galley, color);
        rect
    }

    fn label(&self, at: Pos2, text: &str, color: Color32) {
        self.p.text(at, Align2::CENTER_BOTTOM, text, self.font(0.8), color);
    }

    fn stroke(&self, color: Color32) -> Stroke {
        Stroke::new(1.3_f32, color)
    }
}

fn arrow_head(c: &Ctx, tip: Pos2, up: bool, color: Color32) {
    let (w, h) = (3.2, 5.0);
    let d = if up { h } else { -h };
    c.p.add(Shape::convex_polygon(vec![tip, pos2(tip.x - w, tip.y + d), pos2(tip.x + w, tip.y + d)], color, Stroke::NONE));
}

fn curve(c: &Ctx, points: [Pos2; 3], color: Color32) {
    c.p.add(Shape::QuadraticBezier(QuadraticBezierShape::from_points_stroke(points, false, Color32::TRANSPARENT, c.stroke(color))));
}

/// Pitch above the fretted note, in semitones (the bend height).
fn level(c: &Ctx, note: &Note) -> i32 {
    let open = note.string_fret.and_then(|(s, f)| c.project.tuning.open_strings.get(usize::from(s)).map(|&o| i32::from(o) + i32::from(f)));
    open.map_or(0, |fretted| i32::from(note.midi) - fretted).max(0)
}

/// How a link sits in its chain: a bend that arrives on a note continuing the chain stops at that note's
/// number, and a link leaving a bent note starts there, so bend + release read as one gesture.
struct Chain {
    pre_bend: bool,
    from_bent: bool,
    to_continues: bool,
}

/// The slur above two numbers: its end points and control point, unless they are too close to draw.
fn slur(c: &Ctx, a: Rect, b: Rect, color: Color32) -> Option<(Pos2, Pos2, Pos2)> {
    let (p0, p1) = (pos2(a.center().x, a.top() - 2.0), pos2(b.center().x, b.top() - 2.0));
    if (p1.x - p0.x).abs() < 6.0 {
        return None;
    }
    let ctrl = pos2((p0.x + p1.x) / 2.0, p0.y.min(p1.y) - 0.8 * c.geo.gap);
    curve(c, [p0, ctrl, p1], color);
    Some((p0, p1, ctrl))
}

fn draw_link(c: &Ctx, link: &Link, from: &Note, to: &Note, a: Rect, b: Rect, chain: &Chain) {
    let color = c.st.ink;
    let gap = c.geo.gap;
    match link.kind {
        LinkType::Slide | LinkType::ShiftSlide => {
            let (xa, xb, y) = (a.right() + 2.0, b.left() - 2.0, a.center().y);
            if xb - xa >= 3.0 {
                let d = if to.midi >= from.midi { 0.3 * gap } else { -0.3 * gap };
                c.p.line_segment([pos2(xa, y + d), pos2(xb, y - d)], c.stroke(color));
            }
            if link.kind == LinkType::Slide {
                slur(c, a, b, color);
            }
        }
        LinkType::Bend => {
            let step = 0.5 * gap;
            let (la, lb) = (level(c, from), level(c, to));
            let y_at = |lvl: i32| if lvl == 0 { a.center().y - 0.25 * gap } else { a.top() - lvl as f32 * step };
            let start = pos2(if chain.from_bent { a.center().x } else { a.right() + 1.0 }, y_at(la));
            // Stops at the number, or just after it for a long note so the release never reaches the next one.
            let end_x = if chain.to_continues { b.center().x } else { c.geo.x(c.view, c.times.end_sec(to.id).unwrap_or(0.0)).min(b.right() + gap) };
            let end = pos2(end_x.max(start.x + gap), y_at(lb));
            if chain.pre_bend && la > 0 {
                let x = a.center().x;
                c.p.line_segment([pos2(x, a.top() - 1.0), pos2(x, y_at(la) + 5.0)], c.stroke(color));
                arrow_head(c, pos2(x, y_at(la)), true, color);
                if let Some(t) = bend_label(la) {
                    c.label(pos2(x, y_at(la) - 1.0), &t, color);
                }
            }
            curve(c, [start, pos2(end.x, start.y), end], color);
            arrow_head(c, end, lb >= la, color);
            if let Some(t) = bend_label(lb - la) {
                c.label(pos2(end.x, end.y - 6.0), &t, color);
            }
        }
        LinkType::Legato | LinkType::Tied => {
            let Some((p0, p1, ctrl)) = slur(c, a, b, color) else { return };
            if link.kind == LinkType::Legato {
                let text = if to.legato.is_some_and(|l| l.kind == Legato::PullOff) { "P" } else { "H" };
                c.label(pos2(ctrl.x, 0.5 * ctrl.y + 0.25 * (p0.y + p1.y) - 1.0), text, color);
            }
        }
        LinkType::Dashed => {}
    }
}

pub(super) fn fret_text(n: &Note) -> String {
    let text = n.string_fret.map_or_else(
        || "?".to_owned(),
        |(_, fret)| match n.technique {
            Some(Technique::Dead) => "x".to_owned(),
            Some(Technique::Harmonic) => format!("<{fret}>"),
            _ => fret.to_string(),
        },
    );
    if n.ghost {
        format!("({text})")
    } else {
        text
    }
}

/// Grace notes that start on (or just before) their main note would print on top of it: each one
/// is moved left until its number clears the main note's number and the graces after it.
fn grace_xs(c: &Ctx, mains: &HashSet<u64>) -> HashMap<u64, f32> {
    const GAP: f32 = 2.5;
    let mut by_main: HashMap<u64, Vec<&Note>> = HashMap::new();
    for n in c.project.notes.iter().filter_map(|n| n.grace().filter(|g| mains.contains(&g.main)).map(|g| (g.main, n))) {
        by_main.entry(n.0).or_default().push(n.1);
    }
    let mut out = HashMap::new();
    for (main, mut graces) in by_main {
        let Some(main_note) = c.project.notes.iter().find(|n| n.id == main) else { continue };
        let Some(main_start) = c.times.start_sec(main) else { continue };
        let mut edge = c.geo.x(c.view, main_start) - c.text_width(&fret_text(main_note), 1.0) / 2.0 - GAP;
        graces.sort_by(|a, b| c.times.start_sec(b.id).partial_cmp(&c.times.start_sec(a.id)).unwrap_or(std::cmp::Ordering::Equal));
        for g in graces {
            let Some(start) = c.times.start_sec(g.id) else { continue };
            let half = c.text_width(&fret_text(g), GRACE_SCALE) / 2.0;
            let x = c.geo.x(c.view, start).min(edge - half);
            out.insert(g.id, x);
            edge = x - half - GAP;
        }
    }
    out
}

struct StrokeChord<'a> {
    /// Its notated time: the first note's on the beat, else the main note's.
    at: f64,
    stroke: GraceNote,
    /// The members, then the main note.
    notes: Vec<&'a Note>,
}

fn stroke_chords<'a>(c: &Ctx<'a>) -> Vec<StrokeChord<'a>> {
    let mut groups: HashMap<u64, Vec<&Note>> = HashMap::new();
    for n in &c.project.notes {
        if let Some(g) = n.stroke() {
            groups.entry(g.main).or_default().push(n);
        }
    }
    if groups.is_empty() {
        return Vec::new();
    }
    let mains: HashMap<u64, &Note> = c.project.notes.iter().filter(|n| groups.contains_key(&n.id)).map(|n| (n.id, n)).collect();
    groups
        .into_iter()
        .filter_map(|(id, mut notes)| {
            let (main, stroke) = (*mains.get(&id)?, notes[0].stroke()?);
            let first = notes.iter().filter_map(|n| c.times.start_sec(n.id)).fold(f64::INFINITY, f64::min);
            let at = if stroke.on_beat { first } else { c.times.start_sec(id)? };
            notes.push(main);
            Some(StrokeChord { at, stroke, notes })
        })
        .collect()
}

/// The brush stroke arrow left of each stroke chord, spanning its strings.
fn arpeggios(c: &Ctx, chords: &[StrokeChord]) {
    for chord in chords {
        let ys = chord.notes.iter().filter_map(|n| n.string_fret).map(|(s, _)| c.geo.y(s));
        let Some((top, bottom)) = ys.map(|y| (y, y)).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))) else { continue };
        let (top, bottom) = (top - 0.5 * c.geo.gap, bottom + 0.5 * c.geo.gap);
        crate::staff_view::brush_arrow(c.p, c.geo.x(c.view, chord.at) - 0.9 * c.geo.gap - 6.0, top, bottom, chord.stroke.kind == GraceKind::StrokeUp, c.geo.gap, c.st.ink);
    }
}

/// Draws every note and link in view; returns the hit rectangle of each fret number.
pub(super) fn notes(c: &Ctx, flashes: &[(u64, f64)]) -> Vec<(u64, Rect)> {
    let (t0, t1) = (c.view.x_to_sec(-40.0), c.view.x_to_sec(c.width + 40.0));
    let visible: Vec<(&Note, f64)> = c.project.notes.iter().filter_map(|n| Some((n, c.times.start_sec(n.id)?)).filter(|&(n, s)| s <= t1 && c.times.end_sec(n.id).is_some_and(|e| e >= t0))).collect();
    let ids: HashSet<u64> = visible.iter().map(|(n, _)| n.id).collect();
    let mains: HashSet<u64> = visible.iter().flat_map(|(n, _)| n.grace_of.map(|g| g.main).into_iter().chain([n.id])).collect();
    let all: Vec<Link> = links(&c.project.notes).into_iter().filter(|l| ids.contains(&l.from) || ids.contains(&l.to)).collect();
    let bend_ends: HashSet<u64> = all.iter().filter(|l| l.kind == LinkType::Bend).map(|l| l.to).collect();
    let has_incoming: HashSet<u64> = all.iter().map(|l| l.to).collect();
    let has_outgoing: HashSet<u64> = all.iter().map(|l| l.from).collect();
    let mut rects: HashMap<u64, Rect> = HashMap::new();
    let mut order = Vec::new();
    let graces = grace_xs(c, &mains);
    let chords = stroke_chords(c);
    let chord_at: HashMap<u64, f64> = chords.iter().flat_map(|k| k.notes.iter().map(|n| (n.id, k.at))).collect();
    let pre_bent: HashSet<u64> = visible.iter().filter_map(|(n, _)| n.grace_of.filter(|g| g.kind == GraceKind::PreBend).map(|g| g.main)).collect();
    for &(n, s) in &visible {
        // Its main note carries the fretted number: Guitar Pro shows one number and a vertical arrow.
        if n.grace_of.is_some_and(|g| g.kind == GraceKind::PreBend) {
            continue;
        }
        let s = chord_at.get(&n.id).copied().unwrap_or(s);
        let selected = c.selected.contains(&n.id);
        let flash = flashes.iter().find(|f| f.0 == n.id && f.1 > c.now).map(|f| c.st.flash.gamma_multiply(((f.1 - c.now) / FLASH_SEC) as f32));
        let x = graces.get(&n.id).copied().unwrap_or_else(|| c.geo.x(c.view, s));
        let scale = if n.grace().is_some() { GRACE_SCALE } else { 1.0 };
        let rect = match n.string_fret {
            Some((string, fret)) => {
                let bend_end = bend_ends.contains(&n.id);
                let parenthesised = bend_end && !n.ghost && !matches!(n.technique, Some(Technique::Dead | Technique::Harmonic));
                let text = if parenthesised { format!("({fret})") } else { fret_text(n) };
                let color = if selected {
                    c.st.selected
                } else if bend_end {
                    c.st.ink.gamma_multiply(0.55)
                } else {
                    c.st.ink
                };
                let rect = c.number(pos2(x, c.geo.y(string)), &text, scale, color, flash);
                if n.locked_fret {
                    c.p.circle_filled(pos2(x, rect.bottom() + 1.5), 1.4, color);
                }
                if let Some(tag) = harmonic_tag(n.technique) {
                    c.label(pos2(x, rect.top() - 1.0), tag, color);
                }
                rect
            }
            None => c.number(pos2(x, c.geo.y(0) - 0.5 * c.geo.gap * (c.geo.strings as f32 - 1.0)), "?", scale, c.st.error, flash),
        };
        if pre_bent.contains(&n.id) && !has_outgoing.contains(&n.id) && level(c, n) > 0 {
            let (x, top) = (rect.center().x, rect.top() - 1.0);
            let tip = top - 0.5 * c.geo.gap * level(c, n) as f32;
            c.p.line_segment([pos2(x, top), pos2(x, tip + 5.0)], c.stroke(c.st.ink));
            arrow_head(c, pos2(x, tip), true, c.st.ink);
            if let Some(t) = bend_label(level(c, n)) {
                c.label(pos2(x, tip - 1.0), &t, c.st.ink);
            }
        }
        rects.insert(n.id, rect);
        order.push((n.id, rect));
    }
    arpeggios(c, &chords);
    let by_id: HashMap<u64, &Note> = visible.iter().map(|&(n, _)| (n.id, n)).collect();
    for link in &all {
        let (Some(&a), Some(&b)) = (rects.get(&link.from), rects.get(&link.to)) else { continue };
        if let (Some(&from), Some(&to)) = (by_id.get(&link.from), by_id.get(&link.to)) {
            if from.string_fret.is_some() && to.string_fret.is_some() && from.string_fret.map(|s| s.0) == to.string_fret.map(|s| s.0) {
                let chain = Chain { pre_bend: !has_incoming.contains(&link.from), from_bent: bend_ends.contains(&link.from), to_continues: has_outgoing.contains(&link.to) };
                draw_link(c, link, from, to, a, b, &chain);
            }
        }
    }
    order
}

/// Rhythm stems under the tab, from the staff layout: stem, beams and flags, dots.
pub(super) fn stems(c: &Ctx, layout: &StaffLayout) {
    let color = c.st.ink.gamma_multiply(0.8);
    let top = c.geo.y(0) + 0.9 * c.geo.gap;
    let bottom = top + c.st.stem_height - 0.9 * c.geo.gap - 6.0;
    let stroke = Stroke::new(1.0_f32, color);
    let flags = |i: usize| (layout.events[i].duration.base as usize).saturating_sub(2);
    let x = |i: usize| c.geo.x(c.view, layout.events[i].x_sec);
    let (lo, hi) = (c.view.x_to_sec(-20.0), c.view.x_to_sec(c.width + 20.0));
    let mut beamed = HashSet::new();
    for beam in &layout.beams {
        let ev = &beam.events;
        beamed.extend(ev.iter().copied());
        let Some((&first, &last)) = ev.first().zip(ev.last()) else { continue };
        if layout.events[last].x_end_sec < lo || layout.events[first].x_sec > hi {
            continue;
        }
        for level in 1..=3 {
            let y = bottom - 4.0 * (level - 1) as f32;
            for (k, &i) in ev.iter().enumerate().filter(|&(_, &i)| flags(i) >= level) {
                let joined = ev.get(k + 1).is_some_and(|&j| flags(j) >= level);
                let joined_before = k > 0 && flags(ev[k - 1]) >= level;
                if joined {
                    c.p.line_segment([pos2(x(i), y), pos2(x(ev[k + 1]), y)], Stroke::new(2.0_f32, color));
                } else if level > 1 && !joined_before {
                    let dx = if i == first { 5.0 } else { -5.0 };
                    c.p.line_segment([pos2(x(i), y), pos2(x(i) + dx, y)], Stroke::new(2.0_f32, color));
                }
            }
        }
    }
    for (i, e) in layout.events.iter().enumerate() {
        let xi = x(i);
        if e.rest || e.x_end_sec < lo || e.x_sec > hi {
            continue;
        }
        if e.duration.base as usize > 0 {
            c.p.line_segment([pos2(xi, top), pos2(xi, bottom)], stroke);
        }
        if !beamed.contains(&i) {
            for k in 0..flags(i) {
                let y = bottom - 4.0 * k as f32;
                c.p.line_segment([pos2(xi, y), pos2(xi + 5.0, y - 5.0)], stroke);
            }
        }
        for d in 0..e.duration.dots {
            c.p.circle_filled(pos2(xi + 4.0 + 4.0 * f32::from(d), bottom + 3.0), 1.2, color);
        }
    }
}
