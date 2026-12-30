//! The one painter of notes and links, shared by the editor, previews, repeat copies and demos. Everything but
//! the text is built into meshes once per look and kept with the scene.

use std::collections::HashSet;

use egui::epaint::RectShape;
use egui::{pos2, vec2, Align2, Color32, FontId, Mesh, Painter, Pos2, Rect, Shape};
use fretscribe_core::{midi_to_name, Technique};
use std::sync::Arc;

use super::glyphs::{thickness, Glyph, GlyphItem, LinkKind, NoteMetrics, Scene};

/// The drawing constants of notes and links.
pub(crate) mod style {
    /// Width of the light and dark edges, and the outer corner radius.
    pub const BEVEL_PX: f32 = 2.0;
    pub const CORNER_PX: f32 = 2.0;
    /// HSL offsets (hue in degrees, saturation, lightness) of the edges from the accent.
    pub const LIGHT_HSL: [f32; 3] = [8.41, 0.143, 0.112];
    pub const DARK_HSL: [f32; 3] = [0.05, 0.006, -0.188];
    pub const DEAD_SATURATION: f32 = 0.5;
    /// 45 degree stripes, measured across them.
    pub const STRIPE_PX: f32 = 9.0;
    pub const STRIPE_PERIOD_PX: f32 = 18.0;
    pub const STRIPE_ALPHA: f32 = 0.25;
    pub const VIBRATO_ALPHA: f32 = 0.4;
    pub const OVERLAY_ALPHA: f32 = 0.25;
    /// Previews.
    pub const COPY_OPACITY: f32 = 0.45;
    /// Repeat copies are opaque: their colors darkened and greyed, their names and technique marks faded.
    pub const REPEAT_SHADE: f32 = 0.7;
    pub const REPEAT_SATURATION: f32 = 0.5;
    pub const REPEAT_INK_OPACITY: f32 = 0.7;
    pub const TAG_SCALE: f32 = 0.8;
    /// Names need this row height, and keep this far from the ends of a note.
    pub const NAME_MIN_HEIGHT_PX: f32 = 9.0;
    pub const NAME_MARGIN_PX: f32 = 2.0;
    /// Note shadow: growth of the note rect (left and top, right and bottom), radius and blur width (sigma 2).
    pub const SHADOW_GROW: (f32, f32) = (2.0, 4.0);
    pub const SHADOW_RADIUS: f32 = 4.0;
    pub const SHADOW_BLUR: f32 = 7.0;
    pub const SHADOW_ALPHA: f32 = 0.66;
    pub const LINK_MAX: f32 = 4.0;
    pub const LINK_PER_HEIGHT: f32 = 0.2;
    pub const LINK_MIN: f32 = 1.0;
    pub const HEAD_PER_THICKNESS: f32 = 1.25;
    pub const DASH_PER_THICKNESS: f32 = 0.5;
    pub const GAP_PER_THICKNESS: f32 = 2.0;
    pub const LINK_SHADOW_EXTRA: f32 = 3.0;
    pub const LINK_SHADOW_OFFSET: f32 = 0.5;
    /// Half the width of the fading edge of a link shadow (sigma 2).
    pub const LINK_SHADOW_SOFT: f32 = 2.0;
    pub const HIT_MIN_PX: f32 = 6.0;
    /// How far past its ends a note can be grabbed to resize it.
    pub const EDGE_OVERSHOOT_PX: f32 = 4.0;
}

const FEATHER: f32 = 0.6;

fn hsl([h, s, l]: [f32; 3]) -> Color32 {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let (r, g, b) = match (h / 60.0).rem_euclid(6.0) as u8 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    Color32::from_rgb(byte(r + m), byte(g + m), byte(b + m))
}

fn to_hsl(c: Color32) -> [f32; 3] {
    let [r, g, b] = [c.r(), c.g(), c.b()].map(|v| f32::from(v) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (d, l) = (max - min, (max + min) / 2.0);
    if d == 0.0 {
        return [0.0, 0.0, l];
    }
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h * 60.0, d / (1.0 - (2.0 * l - 1.0).abs()), l]
}

/// The opaque `c` with its distance from grey (its luma) scaled by `saturation`, then its channels by `shade`.
fn muted(c: Color32, saturation: f32, shade: f32) -> Color32 {
    let luma = 0.299 * f32::from(c.r()) + 0.587 * f32::from(c.g()) + 0.114 * f32::from(c.b());
    let channel = |v: u8| ((luma + (f32::from(v) - luma) * saturation) * shade).round() as u8;
    Color32::from_rgb(channel(c.r()), channel(c.g()), channel(c.b()))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Palette {
    pub base: Color32,
    pub light: Color32,
    pub dark: Color32,
}

impl Palette {
    pub fn new(accent: Color32, dead: bool) -> Self {
        let [h, s, l] = to_hsl(accent);
        let shade = |[dh, ds, dl]: [f32; 3]| {
            let s = (s + if s > 0.0 { ds } else { 0.0 }).clamp(0.0, 1.0);
            hsl([(h + dh).rem_euclid(360.0), s * if dead { style::DEAD_SATURATION } else { 1.0 }, (l + dl).clamp(0.0, 1.0)])
        };
        Self { base: shade([0.0; 3]), light: shade(style::LIGHT_HSL), dark: shade(style::DARK_HSL) }
    }

    fn muted(self, (saturation, shade): (f32, f32)) -> Self {
        let [base, light, dark] = [self.base, self.light, self.dark].map(|c| muted(c, saturation, shade));
        Self { base, light, dark }
    }
}

/// A convex polygon, as a fan.
fn polygon(mesh: &mut Mesh, points: &[Pos2], color: Color32) {
    shaded(mesh, points, |_| color);
}

fn shaded(mesh: &mut Mesh, points: &[Pos2], color: impl Fn(Pos2) -> Color32) {
    if points.len() < 3 {
        return;
    }
    let first = mesh.vertices.len() as u32;
    for &p in points {
        mesh.colored_vertex(p, color(p));
    }
    for i in 2..points.len() as u32 {
        mesh.add_triangle(first, first + i - 1, first + i);
    }
}

/// The part of the convex `points` where `side` is not negative (`side` linear).
fn clip(points: &[Pos2], side: impl Fn(Pos2) -> f32) -> Vec<Pos2> {
    let mut out = Vec::with_capacity(points.len() + 1);
    for (i, &a) in points.iter().enumerate() {
        let b = points[(i + 1) % points.len()];
        let (sa, sb) = (side(a), side(b));
        if sa >= 0.0 {
            out.push(a);
        }
        if (sa >= 0.0) != (sb >= 0.0) {
            out.push(a.lerp(b, sa / (sa - sb)));
        }
    }
    out
}

/// The part of `points` inside the convex `face`, its corners clockwise on screen.
pub(crate) fn within(points: Vec<Pos2>, face: &[Pos2]) -> Vec<Pos2> {
    face.iter().zip(face.iter().cycle().skip(1)).fold(points, |p, (&a, &b)| clip(&p, |q| (b.x - a.x) * (q.y - a.y) - (b.y - a.y) * (q.x - a.x)))
}

/// `over` multiplied onto `under` at strength `a`.
pub(crate) fn multiply(under: Color32, over: Color32, a: f32) -> Color32 {
    let channel = |u: u8, o: u8| (f32::from(u) * (1.0 - a * (1.0 - f32::from(o) / 255.0))).round() as u8;
    Color32::from_rgb(channel(under.r(), over.r()), channel(under.g(), over.g()), channel(under.b(), over.b()))
}

/// Clockwise on screen.
fn corners(r: Rect) -> [Pos2; 4] {
    [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()]
}

/// The stripes over `r`, inside `visible`, their pattern starting at x = `origin`.
pub(crate) fn stripes(r: Rect, visible: Rect, origin: f32) -> Vec<Vec<Pos2>> {
    let r = r.intersect(visible);
    if !r.is_positive() {
        return Vec::new();
    }
    // Along x + y the 45 degree bands are sqrt(2) times wider.
    let (width, period) = (style::STRIPE_PX * std::f32::consts::SQRT_2, style::STRIPE_PERIOD_PX * std::f32::consts::SQRT_2);
    let u = |p: Pos2| p.x - origin + p.y - r.top();
    let corners = corners(r);
    let first = (u(r.left_top()) / period).floor() as i64;
    let last = (u(r.right_bottom()) / period).floor() as i64;
    (first..=last)
        .map(|i| {
            let from = i as f32 * period;
            clip(&clip(&corners, |p| u(p) - from), |p| from + width - u(p))
        })
        .filter(|p| p.len() > 2)
        .collect()
}

/// The part of `shape` inside `area`, in `color`: the alpha of `shape` is kept as coverage.
fn recolored(mesh: &mut Mesh, shape: &Mesh, area: &[Pos2], color: Color32) {
    let cross = |u: egui::Vec2, v: egui::Vec2| u.x * v.y - u.y * v.x;
    for t in shape.indices.as_chunks::<3>().0 {
        let [a, b, c] = [0, 1, 2].map(|i| shape.vertices[t[i] as usize]);
        let (ab, ac) = (b.pos - a.pos, c.pos - a.pos);
        let det = cross(ab, ac);
        if det == 0.0 {
            continue;
        }
        let [aa, ba, ca] = [a, b, c].map(|v| f32::from(v.color.a()) / 255.0);
        shaded(mesh, &within(vec![a.pos, b.pos, c.pos], area), |p| {
            let (wb, wc) = (cross(p - a.pos, ac) / det, cross(ab, p - a.pos) / det);
            color.gamma_multiply((aa + wb * (ba - aa) + wc * (ca - aa)).clamp(0.0, 1.0))
        });
    }
}

struct NoteLook {
    palette: Palette,
    striped: bool,
    vibrato: bool,
    hovered: bool,
    selected: bool,
    opacity: f32,
}

fn paint_note(mesh: &mut Mesh, r: Rect, look: &NoteLook, visible: Rect, origin: f32) {
    let faded = |c: Color32, a: f32| c.gamma_multiply(a * look.opacity);
    let Palette { base, light, dark } = look.palette;
    let k = style::BEVEL_PX.min(r.width() / 2.0).min(r.height() / 2.0);
    // Half the chamfer that rounds the outer corners.
    let c = style::CORNER_PX.min(k) * 0.3;
    let (x0, y0, x1, y1) = (r.left(), r.top(), r.right(), r.bottom());
    let inner = r.shrink(k);
    let middle = corners(inner);
    let (tl, tr, br, bl) = (pos2(x0 + c, y0 + c), pos2(x1 - c, y0 + c), pos2(x1 - c, y1 - c), pos2(x0 + c, y1 - c));
    let top = [pos2(x0 + 2.0 * c, y0), pos2(x1 - 2.0 * c, y0), tr, inner.right_top(), inner.left_top(), tl];
    let left = [tl, inner.left_top(), inner.left_bottom(), bl, pos2(x0, y1 - 2.0 * c), pos2(x0, y0 + 2.0 * c)];
    let bottom = [bl, inner.left_bottom(), inner.right_bottom(), br, pos2(x1 - 2.0 * c, y1), pos2(x0 + 2.0 * c, y1)];
    let right = [tr, pos2(x1, y0 + 2.0 * c), pos2(x1, y1 - 2.0 * c), br, inner.right_bottom(), inner.right_top()];
    let faces: [(&[Pos2], Color32); 5] = [(&middle, base), (&top, light), (&left, light), (&bottom, dark), (&right, dark)];
    for (face, color) in faces {
        polygon(mesh, face, faded(color, 1.0));
    }
    // What lies under the vibrato, which stays inside the bevel.
    let mut under = vec![(middle.to_vec(), base)];
    if look.striped {
        for band in stripes(r, visible, origin) {
            // egui cannot blend by multiplying: each face gets the color the blend would give.
            for (i, (face, color)) in faces.into_iter().enumerate() {
                let (piece, color) = (within(band.clone(), face), multiply(color, dark, style::STRIPE_ALPHA));
                polygon(mesh, &piece, faded(color, 1.0));
                // A piece without area would clip nothing.
                if i == 0 && piece.len() > 2 {
                    under.push((piece, color));
                }
            }
        }
    }
    if look.vibrato && r.width() >= 12.0 {
        let wave = crate::note_grid::wave_mesh(x0 + 2.0, x1 - 2.0, r.center().y, r.height() * 0.25, Color32::WHITE);
        for (area, color) in &under {
            recolored(mesh, &wave, area, faded(multiply(*color, dark, style::VIBRATO_ALPHA), 1.0));
        }
    }
    if look.selected || look.hovered {
        // No alpha: egui adds such a colour, the nearest to a screen blend.
        let [cr, cg, cb, _] = light.to_array().map(|v| (f32::from(v) * style::OVERLAY_ALPHA * look.opacity) as u8);
        polygon(mesh, &corners(r), Color32::from_rgba_premultiplied(cr, cg, cb, 0));
    }
    if look.selected {
        let white = faded(Color32::WHITE, 1.0);
        let inside = r.shrink(1.0_f32.min(r.width() / 2.0));
        for (a, b) in
            [(r.left_top(), pos2(x1, inside.top())), (pos2(x0, inside.bottom()), r.right_bottom()), (pos2(x0, inside.top()), inside.left_bottom()), (inside.right_top(), pos2(x1, inside.bottom()))]
        {
            mesh.add_colored_rect(Rect::from_min_max(a, b), white);
        }
    }
}

/// A stroke of half width `half` along `points`, fading out over `feather` around it, with round caps.
/// One strip, so a translucent color stays uniform.
pub(crate) fn ribbon(mesh: &mut Mesh, points: &[Pos2], half: f32, feather: f32, color: Color32) {
    const CAP: usize = 6;
    let (inner, outer) = ((half - feather).max(0.0), half + feather);
    let dirs: Vec<egui::Vec2> = points.windows(2).map(|w| (w[1] - w[0]).normalized()).collect();
    let Some((&first, &last)) = dirs.first().zip(dirs.last()) else { return };
    // Cross-sections: centre, offset to one side per unit of width.
    let mut sections: Vec<(Pos2, egui::Vec2, egui::Vec2)> = Vec::with_capacity(points.len() + 2 * CAP);
    let cap = |sections: &mut Vec<_>, at: Pos2, dir: egui::Vec2, i: usize| {
        let (sin, cos) = (i as f32 / CAP as f32 * std::f32::consts::FRAC_PI_2).sin_cos();
        let n = dir.rot90() * cos;
        sections.push((at, n + dir * sin, -n + dir * sin));
    };
    (1..=CAP).rev().for_each(|i| cap(&mut sections, points[0], -first, i));
    // The caps of the start point backwards, so their sides are swapped back.
    sections.iter_mut().for_each(|s| std::mem::swap(&mut s.1, &mut s.2));
    for (i, &p) in points.iter().enumerate() {
        let (a, b) = (dirs[i.saturating_sub(1)], dirs[i.min(dirs.len() - 1)]);
        let mid = (a + b).normalized();
        let n = mid.rot90() / mid.dot(a).max(0.5);
        sections.push((p, n, -n));
    }
    (1..=CAP).for_each(|i| cap(&mut sections, points[points.len() - 1], last, i));
    let start = mesh.vertices.len() as u32;
    for &(at, a, b) in &sections {
        for (offset, c) in [(a * outer, Color32::TRANSPARENT), (a * inner, color), (b * inner, color), (b * outer, Color32::TRANSPARENT)] {
            mesh.colored_vertex(at + offset, c);
        }
    }
    for s in 0..sections.len() as u32 - 1 {
        for q in 0..3 {
            let v = start + 4 * s + q;
            mesh.add_triangle(v, v + 1, v + 4);
            mesh.add_triangle(v + 1, v + 5, v + 4);
        }
    }
}

fn dashes(points: &[Pos2], dash: f32, gap: f32) -> Vec<[Pos2; 2]> {
    let mut out = Vec::new();
    for w in points.windows(2) {
        let (len, dir) = ((w[1] - w[0]).length(), (w[1] - w[0]).normalized());
        let mut at = 0.0;
        while at < len && dash + gap > 0.0 {
            out.push([w[0] + dir * at, w[0] + dir * (at + dash).min(len)]);
            at += dash + gap;
        }
    }
    out
}

fn paint_link(shadows: &mut Mesh, links: &mut Mesh, kind: LinkKind, path: &[Pos2], head: Option<&[Pos2; 3]>, t: f32, fill: Color32) {
    let black = Color32::BLACK.gamma_multiply(style::SHADOW_ALPHA * f32::from(fill.a()) / 255.0);
    let offset = vec2(style::LINK_SHADOW_OFFSET, style::LINK_SHADOW_OFFSET);
    let mut stroke = |points: &[Pos2]| {
        let shifted: Vec<Pos2> = points.iter().map(|&p| p + offset).collect();
        ribbon(shadows, &shifted, (t + style::LINK_SHADOW_EXTRA) / 2.0, style::LINK_SHADOW_SOFT, black);
        ribbon(links, points, t / 2.0, FEATHER, fill);
    };
    if kind == LinkKind::PreBend {
        dashes(path, style::DASH_PER_THICKNESS * t, style::GAP_PER_THICKNESS * t).iter().for_each(|d| stroke(d));
    } else {
        stroke(path);
    }
    if let Some(head) = head {
        stroke(head);
    }
}

/// How one painting of a scene differs from another.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub selected: HashSet<u64>,
    pub hovered: HashSet<u64>,
    /// Notes of repeat copies.
    pub dimmed: HashSet<u64>,
    pub opacity: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self { selected: HashSet::new(), hovered: HashSet::new(), dimmed: HashSet::new(), opacity: 1.0 }
    }
}

/// What a look and a place make of a scene, text aside.
#[derive(Debug)]
pub(crate) struct Built {
    key: (Look, Color32, Rect),
    shadows: Vec<Shape>,
    notes: Arc<Mesh>,
    link_shadows: Arc<Mesh>,
    links: Arc<Mesh>,
}

/// The saturation and shade of the colors of a note and of its links.
fn tone_of(look: &Look, id: u64) -> (f32, f32) {
    if look.dimmed.contains(&id) {
        (style::REPEAT_SATURATION, style::REPEAT_SHADE)
    } else {
        (1.0, 1.0)
    }
}

/// The opacity of the name and technique mark of a note.
fn ink_opacity(look: &Look, id: u64) -> f32 {
    look.opacity * if look.dimmed.contains(&id) { style::REPEAT_INK_OPACITY } else { 1.0 }
}

fn build(scene: &Scene, items: &[GlyphItem], m: &NoteMetrics, key: (Look, Color32, Rect), origin: f32) -> Built {
    let (look, accent, visible) = (&key.0, key.1, key.2);
    let reach = visible.expand(style::SHADOW_BLUR + style::SHADOW_GROW.1);
    let (mut shadows, mut notes) = (Vec::new(), Mesh::default());
    // The layout puts one note glyph per item first, in item order.
    for (g, item) in scene.glyphs.iter().zip(items) {
        let Glyph::Note(r, id) = *g else { continue };
        if !r.intersects(reach) || r.width() <= 0.0 {
            continue;
        }
        let opacity = look.opacity;
        let dead = item.technique == Some(Technique::Dead);
        let (lt, rb) = style::SHADOW_GROW;
        let shadow = Rect::from_min_max(r.min - vec2(lt, lt), r.max + vec2(rb, rb));
        shadows.push(RectShape::filled(shadow, style::SHADOW_RADIUS, Color32::BLACK.gamma_multiply(style::SHADOW_ALPHA * opacity)).with_blur_width(style::SHADOW_BLUR).into());
        let palette = Palette::new(accent, dead).muted(tone_of(look, id));
        let striped = dead || item.ghost || item.grace || item.stroke_main.is_some() || scene.slide_targets.contains(&id);
        paint_note(&mut notes, r, &NoteLook { palette, striped, vibrato: item.vibrato, hovered: look.hovered.contains(&id), selected: look.selected.contains(&id), opacity }, visible, origin);
        if let Some(points) = diamond(r, m, item.technique) {
            let ink = crate::theme::accent_text_on().gamma_multiply(ink_opacity(look, id));
            if item.technique == Some(Technique::PinchHarmonic) {
                polygon(&mut notes, &points[..4], ink);
            }
            ribbon(&mut notes, &points, 0.5, FEATHER, ink);
        }
    }
    let (mut link_shadows, mut links) = (Mesh::default(), Mesh::default());
    let t = thickness(scene.height);
    if t >= style::LINK_MIN {
        for g in &scene.glyphs {
            let Glyph::Link { kind, from_note, path, head, .. } = g else { continue };
            if Rect::from_points(path).expand(t + style::LINK_SHADOW_EXTRA).intersects(visible) {
                paint_link(&mut link_shadows, &mut links, *kind, path, head.as_ref(), t, muted(Color32::WHITE, 1.0, tone_of(look, *from_note).1).gamma_multiply(look.opacity));
            }
        }
    }
    Built { key, shadows, notes: Arc::new(notes), link_shadows: Arc::new(link_shadows), links: Arc::new(links) }
}

/// The outline of a harmonic's diamond at the left of its note, closed.
fn diamond(r: Rect, m: &NoteMetrics, technique: Option<Technique>) -> Option<[Pos2; 5]> {
    let d = m.font_px() / 2.0;
    let fits = matches!(technique, Some(Technique::Harmonic | Technique::PinchHarmonic)) && d > 0.0 && r.width() >= 2.0 * d + 2.0;
    let c = pos2(r.left() + d + 2.0, r.center().y);
    fits.then(|| [c - vec2(0.0, d), c + vec2(d * 0.8, 0.0), c + vec2(0.0, d), c - vec2(d * 0.8, 0.0), c - vec2(0.0, d)])
}

/// Whether a name inked over `text` shows in `area`: whole and off the bevel, clear of the technique `mark`
/// and of the link `strokes` (their bounds and points, `half` wide on each side).
fn name_shows(text: Rect, area: Rect, m: &NoteMetrics, mark: Option<Rect>, strokes: &[(Rect, &[Pos2])], half: f32) -> bool {
    let reach = text.expand(half);
    let corners = corners(reach);
    m.height_px >= style::NAME_MIN_HEIGHT_PX
        && text.left() >= area.left() + style::NAME_MARGIN_PX
        && text.right() <= area.right() - style::NAME_MARGIN_PX
        && !mark.is_some_and(|mark| mark.expand(1.0).intersects(text))
        && !strokes.iter().any(|(bounds, points)| bounds.intersects(reach) && points.windows(2).any(|w| !within(w.to_vec(), &corners).is_empty()))
}

fn paint_text(painter: &Painter, scene: &Scene, items: &[GlyphItem], m: &NoteMetrics, look: &Look) {
    let visible = painter.clip_rect();
    let ink = crate::theme::accent_text_on();
    let t = thickness(scene.height);
    let mut strokes: Vec<(Rect, &[Pos2])> = Vec::new();
    for g in scene.glyphs.iter().filter(|_| t >= style::LINK_MIN) {
        let Glyph::Link { path, head, .. } = g else { continue };
        for points in [Some(path.as_slice()), head.as_ref().map(<[Pos2; 3]>::as_slice)].into_iter().flatten() {
            let bounds = Rect::from_points(points).expand(t / 2.0);
            if bounds.intersects(visible) {
                strokes.push((bounds, points));
            }
        }
    }
    // Text centred or cornered at `at`, and where its ink lands.
    let layout = |text: &str, size: f32, at: Pos2, align: Align2, color: Color32| {
        let galley = painter.layout_no_wrap(text.to_owned(), FontId::monospace(size), color);
        let pos = align.anchor_size(at, galley.size()).min;
        (galley.mesh_bounds.translate(pos.to_vec2()), pos, galley)
    };
    for item in items {
        let Some(r) = scene.rects.get(&item.id).filter(|r| r.intersects(visible)) else { continue };
        let ink = ink.gamma_multiply(ink_opacity(look, item.id));
        let tag = match item.technique {
            Some(Technique::PalmMute) if r.width() >= 14.0 => Some("PM"),
            t @ Some(Technique::Tap | Technique::Slap | Technique::Pop) if r.width() >= 10.0 => crate::note_grid::harmonic_tag(t),
            _ => None,
        };
        let mut mark = diamond(*r, m, item.technique).map(|p| Rect::from_points(&p));
        if let Some(tag) = tag {
            let (rect, pos, galley) = layout(tag, m.font_px() * style::TAG_SCALE, r.left_top() + vec2(2.0, 0.0), Align2::LEFT_TOP, ink);
            painter.galley(pos, galley, ink);
            mark = Some(rect);
        }
        if let Some(area) = scene.name_area(item.id).filter(|_| m.height_px >= style::NAME_MIN_HEIGHT_PX) {
            let name = if item.technique == Some(Technique::Dead) { "X".to_owned() } else { midi_to_name(item.midi) };
            let name = if item.ghost { format!("({name})") } else { name };
            let (rect, pos, galley) = layout(&name, m.font_px(), area.center(), Align2::CENTER_CENTER, ink);
            if name_shows(rect, area, m, mark, &strokes, t / 2.0) {
                painter.galley(pos, galley, ink);
            }
        }
    }
}

/// Note shadows, notes, link shadows, links: each layer over the one before.
pub(crate) fn paint(painter: &Painter, scene: &Scene, items: &[GlyphItem], m: &NoteMetrics, cache: &mut Option<Built>, look: &Look, origin: f32) {
    let key = (look.clone(), crate::theme::accent(), painter.clip_rect());
    if cache.as_ref().is_none_or(|b| b.key != key) {
        *cache = Some(build(scene, items, m, key, origin));
    }
    let Some(built) = cache else { return };
    painter.extend(built.shadows.iter().cloned());
    painter.add(Shape::Mesh(built.notes.clone()));
    paint_text(painter, scene, items, m, look);
    painter.add(Shape::Mesh(built.link_shadows.clone()));
    painter.add(Shape::Mesh(built.links.clone()));
}

#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/ui/spectro/paint.rs"]
mod tests;
