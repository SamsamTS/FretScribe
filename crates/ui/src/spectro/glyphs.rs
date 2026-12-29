//! Pure geometry of the note glyphs: note rectangles and link paths. Note sizes follow the note height `h`
//! (one pitch row), link sizes the link thickness.

use std::collections::{HashMap, HashSet};

use egui::{pos2, vec2, Pos2, Rect};
use fretscribe_core::{grace_target_of, GraceKind, Note, NoteTimes, Technique};

use super::paint::style;
use super::SpectroGeometry;

const MIN_NAME_HEIGHT_PX: f32 = 9.0;
const CURVE_SEGMENTS: usize = 24;
const NAME_FIT: f32 = 0.9;
/// How far past the start of an on-the-beat grace note's right end its link meets the main note.
const ON_BEAT_RUN: f32 = 0.6;
const ON_BEAT_SEC: f64 = 1e-6;

/// Link thickness for notes `h` tall; below one pixel no link is drawn.
pub(crate) fn thickness(h: f32) -> f32 {
    (h * style::LINK_PER_HEIGHT).min(style::LINK_MAX)
}

/// Where a link ends inside a note.
fn inset(r: Rect) -> f32 {
    (r.height() / 2.0).min(r.width() / 4.0)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NoteMetrics {
    pub height_px: f32,
}

impl NoteMetrics {
    pub fn new(row_px: f32) -> Self {
        Self { height_px: row_px }
    }

    pub fn font_px(&self) -> f32 {
        (self.height_px - 2.0).min(11.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    Slide,
    ShiftSlide,
    Bend,
    /// A grace note's plain connection to the note it leads into (no technique).
    Dashed,
    /// Hammer-on, pull-off or tie.
    Legato,
    /// A brush stroke's vertical arrow, from its first note to its main note.
    Stroke,
    PreBend,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitZone {
    Body,
    LeftEdge,
    RightEdge,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Glyph {
    Note(Rect, u64),
    /// `head` is the arrow head: wing, tip, wing.
    Link {
        kind: LinkKind,
        from_note: u64,
        to_note: u64,
        path: Vec<Pos2>,
        head: Option<[Pos2; 3]>,
    },
}

/// What the layout needs of a note, so that real notes and ghost previews share one geometry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GlyphItem {
    pub id: u64,
    pub midi: u8,
    pub start_sec: f64,
    pub end_sec: f64,
    pub link: Option<(u64, LinkKind)>,
    pub legato_from: Option<u64>,
    pub grace: bool,
    pub technique: Option<Technique>,
    pub vibrato: bool,
    pub ghost: bool,
    /// A pre-bend grace note: the main note it bends into.
    pub pre_bend: Option<u64>,
    /// The main note of the brush stroke this note belongs to (not set on the main itself).
    pub stroke_main: Option<u64>,
}

/// How the editor draws the notes of brush strokes (playback keeps the stored times). The notes but the last
/// all span from the first start to the last note's start, so their shared width is the stroke's duration; the
/// last starts with the first on the beat, else where the others end.
fn stroke_shapes(notes: &[Note], times: &NoteTimes) -> HashMap<u64, (f64, f64)> {
    let mut groups: HashMap<u64, Vec<&Note>> = HashMap::new();
    for n in notes.iter().filter(|n| n.stroke().is_some()) {
        groups.entry(n.stroke().map_or(0, |g| g.main)).or_default().push(n);
    }
    let mut out = HashMap::new();
    for (main, members) in groups {
        let sec = |id: u64| times.start_sec(id);
        let (Some(first), Some(main_start), Some(g)) = (members.iter().filter_map(|n| sec(n.id)).reduce(f64::min), sec(main), members[0].stroke()) else { continue };
        for n in &members {
            let Some(end) = times.end_sec(n.id) else { continue };
            out.insert(n.id, (first, main_start.min(end)));
        }
        if let (true, Some(end)) = (g.on_beat, times.end_sec(main)) {
            out.insert(main, (first, end));
        }
    }
    out
}

pub(crate) fn items(notes: &[Note], times: &NoteTimes) -> Vec<GlyphItem> {
    items_in(notes, times, None)
}

/// The ids to lay out for the visible `(from_sec, to_sec)` window: the notes that touch it, their link
/// partners in both directions, and the other members of their grace group, so that every drawn link
/// has both ends.
fn kept_in_window(notes: &[Note], times: &NoteTimes, (from, to): (f64, f64)) -> HashSet<u64> {
    let group = |n: &Note| n.grace_of.map_or(n.id, |g| g.main);
    let visible: HashSet<u64> = notes.iter().filter(|n| matches!((times.start_sec(n.id), times.end_sec(n.id)), (Some(s), Some(e)) if e >= from && s <= to)).map(|n| n.id).collect();
    let groups: HashSet<u64> = notes.iter().filter(|n| visible.contains(&n.id)).map(group).collect();
    let mut keep = visible.clone();
    for n in notes {
        if visible.contains(&n.id) {
            keep.extend(n.link_to);
            keep.extend(n.legato.map(|l| l.from));
        }
        if n.link_to.is_some_and(|t| visible.contains(&t)) || n.legato.is_some_and(|l| visible.contains(&l.from)) || groups.contains(&group(n)) {
            keep.insert(n.id);
        }
    }
    keep
}

/// [`items`] restricted to what [`kept_in_window`] keeps when a window is given.
pub(crate) fn items_in(notes: &[Note], times: &NoteTimes, window: Option<(f64, f64)>) -> Vec<GlyphItem> {
    let keep = window.map(|w| kept_in_window(notes, times, w));
    let legato_sources: HashSet<u64> = notes.iter().filter_map(|n| n.legato.map(|l| l.from)).collect();
    let mut tie_source: HashMap<u64, u64> = HashMap::new();
    for n in notes.iter().filter(|n| n.technique == Some(Technique::Tie)) {
        if let Some(to) = n.link_to {
            tie_source.entry(to).or_insert(n.id);
        }
    }
    let shapes = stroke_shapes(notes, times);
    notes
        .iter()
        .filter(|n| keep.as_ref().is_none_or(|k| k.contains(&n.id)))
        .filter_map(|n| {
            let (start_sec, end_sec) = match shapes.get(&n.id) {
                Some(&shape) => shape,
                None => (times.start_sec(n.id)?, times.end_sec(n.id)?),
            };
            let kind = match n.technique {
                Some(Technique::Bend) => LinkKind::Bend,
                Some(Technique::ShiftSlide) => LinkKind::ShiftSlide,
                _ => LinkKind::Slide,
            };
            let tied = n.technique == Some(Technique::Tie);
            let dashed = (n.grace().is_some() && n.grace_of.is_none_or(|g| g.kind != GraceKind::PreBend) && n.link_to.is_none() && !legato_sources.contains(&n.id))
                .then(|| grace_target_of(notes, times, n.id))
                .flatten();
            Some(GlyphItem {
                id: n.id,
                midi: n.midi,
                start_sec,
                end_sec,
                link: n.link_to.filter(|_| !tied).map(|to| (to, kind)).or(dashed.map(|to| (to, LinkKind::Dashed))),
                legato_from: n.legato.map(|l| l.from).or_else(|| tie_source.get(&n.id).copied()),
                grace: n.grace().is_some(),
                technique: n.technique,
                vibrato: n.vibrato,
                ghost: n.ghost,
                pre_bend: n.grace_of.filter(|g| g.kind == GraceKind::PreBend).map(|g| g.main),
                stroke_main: n.stroke().map(|g| g.main),
            })
        })
        .collect()
}

pub(crate) fn label_visible(rect: Rect, m: &NoteMetrics) -> bool {
    m.height_px >= MIN_NAME_HEIGHT_PX && rect.width() >= NAME_FIT * m.height_px
}

/// Arrow head at `tip`: two wings at 45 degrees going back from it.
fn head(tip: Pos2, up: bool, h: f32) -> [Pos2; 3] {
    let a = style::HEAD_PER_THICKNESS * thickness(h);
    let back = if up { a } else { -a };
    [tip + vec2(-a, back), tip, tip + vec2(a, back)]
}

/// Legato curve between two anchors: handles half way to the apex of the isosceles triangle with 45 degree
/// base angles above them. Anchors on one row give a straight bar.
pub(crate) fn arc(a: Pos2, b: Pos2) -> Vec<Pos2> {
    if (a.y - b.y).abs() < 0.01 {
        return vec![a, b];
    }
    let (l, r) = if a.x <= b.x { (a, b) } else { (b, a) };
    let d = r - l;
    let apex = l + d / 2.0 + vec2(d.y, -d.x) / 2.0;
    cubic(l, l.lerp(apex, 0.5), r.lerp(apex, 0.5), r)
}

fn cubic(p0: Pos2, c1: Pos2, c2: Pos2, p3: Pos2) -> Vec<Pos2> {
    (0..=CURVE_SEGMENTS)
        .map(|i| {
            let t = i as f32 / CURVE_SEGMENTS as f32;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            pos2(a * p0.x + b * c1.x + c * c2.x + d * p3.x, a * p0.y + b * c1.y + c * c2.y + d * p3.y)
        })
        .collect()
}

#[derive(Debug)]
pub(crate) struct Scene {
    pub height: f32,
    /// One note per item, in item order, then the links.
    pub glyphs: Vec<Glyph>,
    pub rects: HashMap<u64, Rect>,
    pub order: Vec<u64>,
    /// Targets of a legato slide (drawn striped).
    pub slide_targets: HashSet<u64>,
    /// Edges that cannot be resized (left, right): the real end of a slide/bend source is the start
    /// of its destination, a grace note is placed by its kind.
    locked: HashMap<u64, [bool; 2]>,
    /// On-the-beat grace note to the note it leads into, whose start it shares.
    covers: HashMap<u64, u64>,
    /// Where the name of the destination of an on-the-beat grace note is centred: between the
    /// arriving link and the leaving one (or the end) of the note.
    name_areas: HashMap<u64, Rect>,
}

impl Scene {
    pub(crate) fn name_area(&self, id: u64) -> Option<Rect> {
        self.name_areas.get(&id).or_else(|| self.rects.get(&id)).copied()
    }

    pub(crate) fn hit(&self, pos: Pos2) -> Option<(u64, HitZone)> {
        // The left edge of an on-the-beat grace note stands for the one of the note it covers.
        let zone_of = |id: u64, r: Rect| {
            let edge = (r.height() / 2.0).min(r.width() / 2.0);
            let locked = |id: u64| self.locked.get(&id).copied().unwrap_or_default();
            if pos.x < r.left() + edge {
                let under = std::iter::successors(Some(id), |u| self.covers.get(u).copied()).take(self.covers.len() + 1).last().unwrap_or(id);
                if !locked(under)[0] {
                    return (under, HitZone::LeftEdge);
                }
            }
            let zone = if pos.x > r.right() - edge && !locked(id)[1] { HitZone::RightEdge } else { HitZone::Body };
            (id, zone)
        };
        let top = |grown: &dyn Fn(Rect) -> Rect| self.order.iter().rev().find_map(|&id| self.rects.get(&id).filter(|r| grown(**r).contains(pos)).map(|r| (id, *r)));
        // Outside every note: notes too small to grab are still picked, then the overshoot grabs an edge that can be
        // resized. Touching notes keep their own pixels.
        top(&|r| r)
            .map(|(id, r)| zone_of(id, r))
            .or_else(|| top(&|r| Rect::from_center_size(r.center(), r.size().max(vec2(style::HIT_MIN_PX, style::HIT_MIN_PX)))).map(|(id, _)| (id, HitZone::Body)))
            .or_else(|| top(&|r| r.expand2(vec2(style::EDGE_OVERSHOOT_PX, 0.0))).map(|(id, r)| zone_of(id, r)).filter(|(_, z)| *z != HitZone::Body))
    }
}

pub(crate) fn layout(geo: &SpectroGeometry, items: &[GlyphItem], m: &NoteMetrics) -> Scene {
    let h = m.height_px;
    let n = items.len();
    let index: HashMap<u64, usize> = items.iter().enumerate().map(|(i, it)| (it.id, i)).collect();
    let base: Vec<(f32, f32, f32)> = items
        .iter()
        .map(|it| {
            let left = geo.sec_to_x(it.start_sec);
            (left, (geo.sec_to_x(it.end_sec) - left).max(0.0), geo.midi_to_y(f32::from(it.midi)))
        })
        .collect();

    let links: Vec<(usize, usize, LinkKind)> = items
        .iter()
        .enumerate()
        .filter_map(|(i, it)| {
            let (to, kind) = it.link?;
            let j = *index.get(&to)?;
            (j != i).then_some((i, j, kind))
        })
        .collect();
    let legatos = items.iter().enumerate().filter_map(|(j, it)| index.get(&it.legato_from?).map(|&i| (i, j, LinkKind::Legato)).filter(|&(i, ..)| i != j));
    let arcs: Vec<(usize, usize, LinkKind)> = links.iter().copied().filter(|l| l.2 == LinkKind::Dashed).chain(legatos).collect();
    let mut dest = vec![None; n];
    for &(i, j, _) in links.iter().chain(&arcs) {
        dest[i] = Some(j);
    }
    // A grace note on the beat starts with the note it leads into and keeps its own length.
    let on_beat: Vec<bool> = (0..n).map(|i| items[i].grace && dest[i].is_some_and(|j| (items[i].start_sec - items[j].start_sec).abs() < ON_BEAT_SEC)).collect();
    // The source of a slide or bend really lasts until its destination: it is drawn as a band, at
    // most a square, never more than half the way, and the link covers the rest.
    let mut band_to = vec![None; n];
    for &(i, j, _) in links.iter().filter(|l| !on_beat[l.0]) {
        band_to[i] = Some(j);
    }

    let rects: Vec<Rect> = (0..n)
        .map(|i| {
            let (left, real, cy) = base[i];
            let width = band_to[i].map_or(real, |j| h.min((base[j].0 - left) / 2.0).max(0.0));
            Rect::from_min_size(pos2(left, cy - h / 2.0), vec2(width, h))
        })
        .collect();

    let mut glyphs: Vec<Glyph> = items.iter().zip(&rects).map(|(it, r)| Glyph::Note(*r, it.id)).collect();
    let link = |kind, i: usize, j: usize, path, head| Glyph::Link { kind, from_note: items[i].id, to_note: items[j].id, path, head };
    // Where links arrive in and leave each note, for the name areas.
    let (mut arrive, mut leave) = (HashMap::new(), HashMap::new());

    for &(i, j, kind) in links.iter().filter(|l| l.2 != LinkKind::Dashed) {
        let (src, dst) = (rects[i], rects[j]);
        let start = src.right_center();
        // Where the link meets the destination: its left edge, or for an on-the-beat grace note a
        // little to the right of the grace note, so that the angle follows the motion.
        let meet = if on_beat[i] { (start.x + ON_BEAT_RUN * h).min(dst.right()).max(start.x + 1.0) } else { dst.left() };
        leave.insert(i, start.x);
        glyphs.push(if kind == LinkKind::Bend {
            let up = items[j].midi >= items[i].midi;
            let tip = pos2(if on_beat[i] { meet } else { dst.left() + inset(dst) }, if up { dst.bottom() } else { dst.top() });
            let wings = head(tip, up, h);
            let stem = pos2(tip.x, wings[0].y);
            let mut path = cubic(start, pos2((start.x + tip.x) / 2.0, start.y), pos2(tip.x, start.y), stem);
            path.push(tip);
            link(kind, i, j, path, Some(wings))
        } else {
            arrive.insert(j, meet);
            link(kind, i, j, vec![start, pos2(meet, dst.center().y)], None)
        });
    }

    for &(i, j, kind) in &arcs {
        let from = pos2(rects[i].right() - inset(rects[i]), rects[i].center().y);
        let mut to_x = rects[j].left() + inset(rects[j]);
        if on_beat[i] {
            to_x = to_x.max(from.x + ON_BEAT_RUN * h).min(rects[j].right());
        }
        leave.insert(i, from.x);
        arrive.insert(j, to_x);
        glyphs.push(link(kind, i, j, arc(from, pos2(to_x, rects[j].center().y)), None));
    }

    let mut strokes: HashMap<u64, Vec<usize>> = HashMap::new();
    for (i, it) in items.iter().enumerate() {
        if let Some(main) = it.stroke_main {
            strokes.entry(main).or_default().push(i);
        }
    }
    for (main, members) in strokes {
        let (Some(&last), Some(&first)) = (index.get(&main), members.iter().min_by(|&&a, &&b| items[a].start_sec.total_cmp(&items[b].start_sec))) else { continue };
        let x = rects[last].left() + inset(rects[last]);
        let (from, tip) = (pos2(x, rects[first].center().y), pos2(x, rects[last].center().y));
        glyphs.push(link(LinkKind::Stroke, first, last, vec![from, tip], Some(head(tip, tip.y < from.y, h))));
    }

    for (i, it) in items.iter().enumerate() {
        let Some(&j) = it.pre_bend.and_then(|main| index.get(&main)) else { continue };
        let from = rects[i].center();
        let tip = pos2(from.x, rects[j].bottom().min(from.y));
        glyphs.push(link(LinkKind::PreBend, i, j, vec![from, tip], Some(head(tip, true, h))));
    }

    let covers = (0..n).filter(|&i| on_beat[i]).filter_map(|i| Some((items[i].id, items[dest[i]?].id))).collect();
    let name_areas = (0..n)
        .filter(|&i| on_beat[i])
        .filter_map(|i| {
            let j = dest[i]?;
            let (from, to) = (*arrive.get(&j)?, leave.get(&j).copied().unwrap_or(rects[j].right()));
            (to > from).then(|| (items[j].id, Rect::from_x_y_ranges(from..=to, rects[j].y_range())))
        })
        .collect();
    let slide_targets = links.iter().filter(|l| l.2 == LinkKind::Slide).map(|l| items[l.1].id).collect();
    let locked = (0..n).map(|i| (items[i].id, [on_beat[i], !on_beat[i] && (band_to[i].is_some() || items[i].grace)])).collect();
    Scene { height: h, glyphs, rects: items.iter().zip(&rects).map(|(it, r)| (it.id, *r)).collect(), order: items.iter().map(|it| it.id).collect(), slide_targets, locked, covers, name_areas }
}

pub fn note_glyphs(geo: &SpectroGeometry, notes: &[Note], times: &NoteTimes, m: &NoteMetrics) -> Vec<Glyph> {
    layout(geo, &items(notes, times), m).glyphs
}

#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/ui/spectro/glyphs.rs"]
mod tests;
