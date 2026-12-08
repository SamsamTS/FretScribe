use egui::{pos2, vec2, Rect};
use fretscribe_core::{generate_measures, Legato, LegatoLink, TempoMap, TimeSignature};

use super::super::hit_test;
use super::*;
use crate::view::{PitchView, TimelineView};

const H: f32 = 20.0;

fn geo() -> SpectroGeometry {
    SpectroGeometry {
        rect: Rect::from_min_size(pos2(100.0, 50.0), vec2(800.0, 24.0 * H)),
        view: TimelineView::new(0.0, 100.0),
        pitch: PitchView { min_midi: 40.0, max_midi: 64.0 },
    }
}

fn metrics() -> NoteMetrics {
    geo().metrics()
}

type Spec = (u64, u8, f64, f64, Option<u64>, Option<Technique>);

fn setup(specs: &[Spec]) -> (Vec<Note>, NoteTimes) {
    let mut next = 1;
    let map = TempoMap::new(&generate_measures(0.0, 20.0, 120.0, TimeSignature::COMMON, &mut next));
    let notes: Vec<Note> = specs
        .iter()
        .map(|&(id, midi, start, end, link, technique)| {
            let mut n = Note::new(id, midi, map.sec_to_pos(start), map.sec_to_pos(end));
            n.link_to = link;
            n.technique = technique;
            n
        })
        .collect();
    let times = NoteTimes::build(&notes, &map);
    (notes, times)
}

fn legato(notes: &mut [Note], to: usize, from: u64) {
    notes[to].legato = Some(LegatoLink { kind: Legato::HammerOn, from });
}

fn glyphs(notes: &[Note], times: &NoteTimes) -> Vec<Glyph> {
    note_glyphs(&geo(), notes, times, &metrics())
}

fn rect_of(g: &[Glyph], id: u64) -> Rect {
    g.iter().find_map(|g| if let Glyph::Note(r, i) = g { (*i == id).then_some(*r) } else { None }).unwrap()
}

fn link_of(g: &[Glyph]) -> (Vec<Pos2>, Option<Pos2>) {
    g.iter().find_map(|g| if let Glyph::Link { path, arrow_tip, .. } = g { Some((path.clone(), *arrow_tip)) } else { None }).unwrap()
}

fn arc_of(g: &[Glyph]) -> Vec<Pos2> {
    g.iter().find_map(|g| if let Glyph::Arc { path, .. } = g { Some(path.clone()) } else { None }).unwrap()
}

fn near(a: Pos2, b: Pos2) {
    assert!(a.distance(b) < 1e-3, "{a:?} != {b:?}");
}

fn mid_of_cubic(p0: Pos2, c1: Pos2, c2: Pos2, p3: Pos2) -> Pos2 {
    pos2((p0.x + 3.0 * c1.x + 3.0 * c2.x + p3.x) / 8.0, (p0.y + 3.0 * c1.y + 3.0 * c2.y + p3.y) / 8.0)
}

#[test]
fn metrics_follow_the_row_height_and_small_notes_lose_their_name() {
    assert_eq!(NoteMetrics::new(5.0).height_px, 5.0);
    let small = NoteMetrics::new(8.0);
    assert!(!label_visible(Rect::from_min_size(pos2(0.0, 0.0), vec2(80.0, 8.0)), 2, &[], &small));
    assert_eq!(metrics().height_px, H);
}

#[test]
fn plain_note_keeps_its_borders_and_is_at_least_3px_wide() {
    let (notes, times) = setup(&[(1, 52, 1.0, 2.0, None, None), (2, 52, 3.0, 3.0, None, None)]);
    let g = glyphs(&notes, &times);
    let (a, b) = (rect_of(&g, 1), rect_of(&g, 2));
    assert!((a.left() - 200.0).abs() < 1e-3 && (a.right() - 300.0).abs() < 1e-3);
    assert!((a.height() - H).abs() < 1e-3 && (a.center().y - geo().midi_to_y(52.0)).abs() < 1e-3);
    assert!((b.width() - MIN_NOTE_PX).abs() < 1e-3);
}

#[test]
fn a_link_source_is_a_band_about_as_wide_as_tall_and_its_left_edge_never_moves() {
    let (notes, times) = setup(&[(1, 52, 1.0, 1.05, Some(2), None), (2, 52, 3.0, 3.05, None, None)]);
    let g = glyphs(&notes, &times);
    assert!((rect_of(&g, 1).width() - (1.0 + BAND_PAD) * H).abs() < 1e-3, "height plus the room for the dots");
    assert!(rect_of(&g, 2).width() < H, "the destination keeps its real width");
    assert!((rect_of(&g, 1).left() - 200.0).abs() < 1e-3 && (rect_of(&g, 2).left() - 400.0).abs() < 1e-3);
}

#[test]
fn the_band_is_squished_to_half_the_way_to_the_destination_and_ignores_the_real_length() {
    let width = |dest: f64, end: f64| {
        let (notes, times) = setup(&[(1, 52, 1.0, end, Some(2), None), (2, 53, dest, dest + 1.0, None, None)]);
        rect_of(&glyphs(&notes, &times), 1).width()
    };
    let full = (1.0 + BAND_PAD) * H;
    for (dest, expect) in [(1.25, 12.5), (1.125, 6.25), (1.5, 25.0), (3.0, full)] {
        assert!((width(dest, 1.05) - expect).abs() < 1e-3, "{dest}");
    }
    assert!((width(1.25, 1.5) - 12.5).abs() < 1e-3 && (width(3.0, 2.9) - full).abs() < 1e-3, "a long real note is a band too");
}

#[test]
fn an_on_the_beat_grace_note_links_forward_with_the_motion_and_never_vertically() {
    use fretscribe_core::{GraceKind, GraceNote};
    for (main_midi, up) in [(55, true), (45, false)] {
        let (mut notes, times) = setup(&[(1, 50, 1.0, 1.5, Some(2), Some(Technique::Slide)), (2, main_midi, 1.0, 2.0, None, None)]);
        notes[0].grace_of = Some(GraceNote { main: 2, kind: GraceKind::Appoggiatura, on_beat: false });
        let g = glyphs(&notes, &times);
        let (path, _) = link_of(&g);
        let (start, end) = (path[0], *path.last().unwrap());
        assert!(end.x > start.x + 1.0 && end.x <= rect_of(&g, 2).right() + 1e-3, "not vertical, over the main note");
        assert_eq!(end.y < start.y, up, "the angle follows the motion");
    }
}

#[test]
fn the_left_edge_of_an_on_the_beat_grace_note_resizes_the_note_it_covers() {
    use fretscribe_core::{GraceKind, GraceNote};
    let (mut notes, times) = setup(&[(2, 50, 1.0, 3.0, None, None), (3, 50, 1.0, 1.5, None, None)]);
    notes[1].grace_of = Some(GraceNote { main: 2, kind: GraceKind::Appoggiatura, on_beat: false });
    notes[1].link_to = Some(2);
    notes[1].technique = Some(Technique::Slide);
    let scene = layout(&geo(), &items(&notes, &times), &metrics());
    let grace = scene.rects[&3];
    for dx in [1.0, -2.0] {
        assert_eq!(scene.hit(pos2(grace.left() + dx, grace.center().y), None, &metrics()), Some((2, HitZone::LeftEdge)));
    }
}

#[test]
fn slide_leaves_the_right_edge_and_arrives_at_the_left_border() {
    let (notes, times) = setup(&[(1, 50, 1.0, 2.0, Some(2), Some(Technique::Slide)), (2, 55, 3.0, 4.0, None, None)]);
    let g = glyphs(&notes, &times);
    let (path, tip) = link_of(&g);
    assert_eq!((path.len(), tip), (2, None));
    near(path[0], rect_of(&g, 1).right_center());
    near(path[1], rect_of(&g, 2).left_center());
}

#[test]
fn flipping_slide_and_bend_changes_only_the_path() {
    let build = |t| {
        let (notes, times) = setup(&[(1, 50, 1.0, 2.0, Some(2), Some(t)), (2, 53, 3.0, 4.0, None, None)]);
        glyphs(&notes, &times)
    };
    let (slide, bend) = (build(Technique::Slide), build(Technique::Bend));
    let notes_of = |g: &[Glyph]| g.iter().filter(|g| matches!(g, Glyph::Note(..))).cloned().collect::<Vec<_>>();
    assert_eq!(notes_of(&slide), notes_of(&bend));
    assert_ne!(link_of(&slide).0, link_of(&bend).0);
    let ends = |g: &[Glyph]| g.iter().find_map(|g| if let Glyph::Link { from_note, to_note, .. } = g { Some((*from_note, *to_note)) } else { None });
    assert_eq!(ends(&slide), ends(&bend));
}

#[test]
fn bend_arrives_vertically_with_a_straight_section_and_the_specified_curve() {
    let h = H;
    for (to_midi, up) in [(53u8, true), (47, false)] {
        let (notes, times) = setup(&[(1, 50, 1.0, 2.0, Some(2), Some(Technique::Bend)), (2, to_midi, 3.0, 3.1, None, None)]);
        let g = glyphs(&notes, &times);
        let (path, tip) = link_of(&g);
        let (src, dst) = (rect_of(&g, 1), rect_of(&g, 2));
        let tip = tip.unwrap();
        let tip_y = if up { dst.bottom() } else { dst.top() };
        near(tip, pos2(dst.left() + h.min(dst.width()) / 2.0, tip_y));
        near(*path.last().unwrap(), tip);
        near(path[0], src.right_center());
        let end = path[path.len() - 2];
        near(end, pos2(tip.x, tip.y + if up { 0.2 * h } else { -0.2 * h }));

        let start = path[0];
        let (dx, dy) = (end.x - start.x, end.y - start.y);
        let reach = h.min(0.66 * dy.abs());
        let c2 = end + vec2(0.0, if up { reach } else { -reach });
        near(path[8], mid_of_cubic(start, start + vec2(0.74 * dx, 0.0), c2, end));
        assert!((path[path.len() - 3].x - tip.x).abs() < 0.2 * dx.abs(), "tangent is vertical at the end");
    }
}

#[test]
fn the_name_of_the_target_of_an_on_the_beat_grace_note_sits_between_the_arriving_dot_and_the_end() {
    use fretscribe_core::{GraceKind, GraceNote};
    let (mut notes, times) = setup(&[(1, 50, 1.0, 1.5, Some(2), Some(Technique::Slide)), (2, 55, 1.0, 3.0, None, None)]);
    notes[0].grace_of = Some(GraceNote { main: 2, kind: GraceKind::Appoggiatura, on_beat: false });
    let items = items(&notes, &times);
    let scene = layout(&geo(), &items, &metrics());
    let (area, rect) = (scene.name_area(2).unwrap(), scene.rects[&2]);
    let arrival = scene.dots.iter().find(|d| d.note_id == 2 && d.side == Side::Left).unwrap().pos.x;
    assert!((area.left() - arrival).abs() < 1e-3 && (area.right() - rect.right()).abs() < 1e-3 && area.left() > rect.left());
    assert_eq!(scene.name_area(1), scene.rects.get(&1).copied(), "other notes are centred as usual");
}

#[test]
fn a_source_overlapping_the_destination_is_still_a_band_with_the_link_reaching_the_destination() {
    let (notes, times) = setup(&[(1, 50, 1.0, 3.0, Some(2), Some(Technique::Slide)), (2, 53, 2.0, 3.0, None, None)]);
    let g = glyphs(&notes, &times);
    let (path, _) = link_of(&g);
    assert!((path[0].x - rect_of(&g, 1).right()).abs() < 1e-3 && (path.last().unwrap().x - rect_of(&g, 2).left()).abs() < 1e-3);
}

#[test]
fn arcs_follow_the_control_points_for_hammer_on_and_pull_off() {
    for (a, b, bulges_left) in [(50u8, 55u8, true), (55, 50, false)] {
        let (mut notes, times) = setup(&[(1, a, 1.0, 1.5, None, None), (2, b, 1.5, 2.0, None, None)]);
        legato(&mut notes, 1, 1);
        let g = glyphs(&notes, &times);
        let path = arc_of(&g);
        let pts = link_points(&geo(), &notes, &times, &metrics(), None);
        let dot = |id, side| pts.iter().find(|p| p.note_id == id && p.side == side).unwrap().pos;
        let (from, to) = (dot(1, Side::Right), dot(2, Side::Left));
        let (low, high) = if a < b { (from, to) } else { (to, from) };
        near(path[0], low);
        near(*path.last().unwrap(), high);
        let d = high - low;
        let expected = mid_of_cubic(low, low + vec2(0.0, 0.4 * d.y), high + vec2(-0.6 * d.x, -0.26 * d.y), high);
        near(path[8], expected);
        let chord_mid = low.x + d.x / 2.0;
        assert_eq!(path[8].x < chord_mid, bulges_left);
    }
}

#[test]
fn link_dots_sit_on_edges_for_slides_and_inset_for_legato() {
    let (notes, times) = setup(&[(1, 50, 1.0, 2.0, Some(2), Some(Technique::Slide)), (2, 52, 3.0, 4.0, None, None)]);
    let g = glyphs(&notes, &times);
    let pts = link_points(&geo(), &notes, &times, &metrics(), None);
    assert_eq!(pts.len(), 2);
    near(pts[0].pos, rect_of(&g, 1).right_center());
    near(pts[1].pos, rect_of(&g, 2).left_center());

    let (mut notes, times) = setup(&[(1, 50, 1.0, 2.0, None, None), (2, 52, 2.0, 2.0625, None, None)]);
    legato(&mut notes, 1, 1);
    let g = glyphs(&notes, &times);
    let pts = link_points(&geo(), &notes, &times, &metrics(), None);
    near(pts[0].pos, pos2(rect_of(&g, 1).right() - 0.4 * H, rect_of(&g, 1).center().y));
    near(pts[1].pos, pos2(rect_of(&g, 2).left() + 3.125, rect_of(&g, 2).center().y));
}

#[test]
fn bend_ends_with_an_arrowhead_not_a_dot() {
    let (notes, times) = setup(&[(1, 50, 1.0, 2.0, Some(2), Some(Technique::Bend)), (2, 52, 3.0, 4.0, None, None)]);
    let pts = link_points(&geo(), &notes, &times, &metrics(), None);
    assert_eq!(pts.iter().map(|p| (p.note_id, p.side)).collect::<Vec<_>>(), vec![(1, Side::Right)]);
}

#[test]
fn free_link_points_appear_only_on_the_hovered_note_and_only_where_no_link_is_attached() {
    let s = Some(Technique::Slide);
    let (notes, times) = setup(&[(1, 50, 0.5, 1.0, None, None), (2, 50, 2.0, 3.0, Some(3), s), (3, 52, 4.0, 5.0, Some(4), s), (4, 52, 6.0, 7.0, None, None)]);
    let sides = |id| link_points(&geo(), &notes, &times, &metrics(), Some(id)).into_iter().filter(|p| p.free && p.note_id == id).map(|p| p.side).collect::<Vec<_>>();
    assert!(link_points(&geo(), &notes, &times, &metrics(), None).iter().all(|p| !p.free));
    assert_eq!(sides(1), vec![Side::Left, Side::Right]);
    let g = glyphs(&notes, &times);
    let free: Vec<_> = link_points(&geo(), &notes, &times, &metrics(), Some(1)).into_iter().filter(|p| p.free).collect();
    near(free[0].pos, rect_of(&g, 1).left_center() + vec2(0.4 * H, 0.0));
    near(free[1].pos, rect_of(&g, 1).right_center() - vec2(0.4 * H, 0.0));
    assert_eq!(sides(2), vec![Side::Left]);
    assert!(sides(3).is_empty());
    assert_eq!(sides(4), vec![Side::Right]);
}

#[test]
fn name_is_hidden_when_a_dot_touches_its_box_and_shown_otherwise() {
    let m = metrics();
    let r = Rect::from_min_size(pos2(100.0, 100.0), vec2(60.0, H));
    assert!(label_visible(r, 2, &[], &m));
    assert!(label_visible(r, 2, &[r.left_center()], &m));
    assert!(!label_visible(r, 2, &[r.center()], &m));
    let box_edge = name_box(r, 2, &m).right_center();
    assert!(!label_visible(r, 2, &[box_edge + vec2(m.dot_radius() * 0.5, 0.0)], &m));
    assert!(!label_visible(Rect::from_min_size(r.min, vec2(0.8 * H, H)), 2, &[], &m), "too narrow");
}

#[test]
fn corner_radius_shrinks_with_the_width() {
    let m = metrics();
    assert!((corner_radius(&m, 100.0) - 0.1 * H).abs() < 1e-6);
    assert!((corner_radius(&m, 4.0) - 1.0).abs() < 1e-6);
}

#[test]
fn hit_priority_is_dot_then_path_then_edge_then_body() {
    let s = Some(Technique::Slide);
    let (mut notes, times) = setup(&[(1, 50, 1.0, 2.0, Some(2), s), (2, 55, 3.0, 4.0, None, None), (3, 45, 1.0, 2.0, None, None), (4, 48, 2.0, 3.0, None, None)]);
    legato(&mut notes, 3, 3);
    let g = geo();
    let glyph = glyphs(&notes, &times);
    let at = |p| hit_test(&g, &notes, &times, p, None);
    let (r1, r2) = (rect_of(&glyph, 1), rect_of(&glyph, 2));
    assert_eq!(at(r1.right_center() + vec2(3.0, 0.0)), Some((1, HitZone::LinkRight)));
    assert_eq!(at(r2.left_center() - vec2(3.0, 0.0)), Some((2, HitZone::LinkLeft)));
    let (path, _) = link_of(&glyph);
    assert_eq!(at(path[0].lerp(path[1], 0.5)), Some((1, HitZone::Line)));
    assert_eq!(at(r1.left_center() + vec2(2.0, 0.0)), Some((1, HitZone::LeftEdge)));
    assert_eq!(at(r1.center()), Some((1, HitZone::Body)));
    assert_eq!(at(r1.right_center() - vec2(9.0, 0.0)), Some((1, HitZone::Body)));
    let top_right = pos2(r1.right() - 2.0, r1.top() + 1.0);
    assert_eq!(at(top_right), Some((1, HitZone::Body)), "the right edge of a link source is locked");
    let arc = arc_of(&glyph);
    let on_arc = arc[8] + vec2(0.0, -1.0);
    assert_eq!(at(on_arc), Some((4, HitZone::Arc)));
    assert_eq!(at(pos2(900.0, 500.0)), None);
}

#[test]
fn bend_hits_as_an_arrow_and_free_points_need_the_hover() {
    let (notes, times) = setup(&[(1, 50, 1.0, 2.0, Some(2), Some(Technique::Bend)), (2, 55, 3.0, 4.0, None, None), (3, 45, 6.0, 7.0, None, None)]);
    let g = geo();
    let glyph = glyphs(&notes, &times);
    let (path, _) = link_of(&glyph);
    assert_eq!(hit_test(&g, &notes, &times, path[8], None), Some((1, HitZone::Arrow)));
    let left = rect_of(&glyph, 3).left_center() + vec2(0.4 * H, 0.0);
    assert_eq!(hit_test(&g, &notes, &times, left, None), Some((3, HitZone::Body)));
    assert_eq!(hit_test(&g, &notes, &times, left, Some(3)), Some((3, HitZone::LinkLeft)));
}

#[test]
fn chevron_arms_point_back_from_the_tip() {
    let m = metrics();
    let [a, tip, b] = chevron(pos2(10.0, 10.0), true, &m);
    assert!(a.y > tip.y && b.y > tip.y && (a.distance(tip) - 0.2 * H * 2f32.sqrt()).abs() < 1e-3);
    assert!(chevron(tip, false, &m)[0].y < tip.y);
}

#[test]
fn edges_can_be_grabbed_a_few_pixels_past_the_ends_without_stealing_touching_notes() {
    let (notes, times) = setup(&[(1, 50, 1.0, 2.0, None, None), (2, 55, 5.0, 6.0, None, None), (3, 55, 6.0, 7.0, None, None)]);
    let g = geo();
    let glyph = glyphs(&notes, &times);
    let at = |p| hit_test(&g, &notes, &times, p, None);
    let r1 = rect_of(&glyph, 1);
    assert_eq!(at(r1.right_center() + vec2(3.0, 0.0)), Some((1, HitZone::RightEdge)));
    assert_eq!(at(r1.left_center() - vec2(3.0, 0.0)), Some((1, HitZone::LeftEdge)));
    assert_eq!(at(r1.right_center() + vec2(EDGE_OVERSHOOT_PX + 1.0, 0.0)), None);
    let r2 = rect_of(&glyph, 2);
    assert_eq!(at(r2.right_center() - vec2(2.0, 0.0)), Some((2, HitZone::RightEdge)));
}

#[test]
fn grace_notes_keep_a_minimum_width_and_the_legato_arc_to_their_main_note() {
    let (mut notes, times) = setup(&[(1, 50, 1.0, 1.0 + 0.04, None, None), (2, 52, 1.04, 2.0, None, None), (3, 50, 3.0, 3.04, None, None)]);
    notes[0].grace_of = Some(fretscribe_core::GraceNote { main: 2, kind: fretscribe_core::GraceKind::Acciaccatura, on_beat: false });
    legato(&mut notes, 1, 1);
    let glyphs = note_glyphs(&geo(), &notes, &times, &metrics());
    let width = |id| glyphs.iter().find_map(|g| match g { Glyph::Note(r, i) if *i == id => Some(r.width()), _ => None }).unwrap();
    assert!((width(1) - MIN_GRACE_PX).abs() < 1e-3, "a 4 px grace note is widened to the minimum");
    assert!((width(3) - MIN_NOTE_PX).abs() < 1e-3 || width(3) >= MIN_NOTE_PX);
    assert!(glyphs.iter().any(|g| matches!(g, Glyph::Arc { from: 1, to: 2, .. })));
}

#[test]
fn an_unlinked_grace_note_is_joined_to_its_main_note_by_a_dashed_connector() {
    let (mut notes, times) = setup(&[(1, 50, 1.0, 1.04, None, None), (2, 52, 1.5, 2.0, None, None)]);
    notes[0].grace_of = Some(fretscribe_core::GraceNote { main: 2, kind: fretscribe_core::GraceKind::Acciaccatura, on_beat: false });
    let glyphs = note_glyphs(&geo(), &notes, &times, &metrics());
    assert!(glyphs.iter().any(|g| matches!(g, Glyph::Link { kind: LinkKind::Dashed, from_note: 1, to_note: 2, .. })));
    let Some(Glyph::Link { path, .. }) = glyphs.iter().find(|g| matches!(g, Glyph::Link { .. })) else { panic!("no connector") };
    let mid = path[0] + (path[path.len() - 1] - path[0]) * 0.5;
    assert_eq!(hit_test(&geo(), &notes, &times, mid, None), Some((1, HitZone::Line)));
    notes[0].link_to = Some(2);
    notes[0].technique = Some(Technique::Slide);
    let slid = note_glyphs(&geo(), &notes, &times, &metrics());
    assert!(slid.iter().any(|g| matches!(g, Glyph::Link { kind: LinkKind::Slide, .. })) && !slid.iter().any(|g| matches!(g, Glyph::Link { kind: LinkKind::Dashed, .. })));
}

#[test]
fn windowed_items_match_full_layout_and_keep_link_partners() {
    let s = Some(Technique::Slide);
    let (mut notes, times) = setup(&[(1, 50, 1.0, 2.0, Some(2), s), (2, 55, 15.0, 16.0, None, None), (3, 45, 6.0, 7.0, None, None), (4, 48, 17.0, 18.0, None, None)]);
    legato(&mut notes, 3, 2);
    let full = items(&notes, &times);
    let win = items_in(&notes, &times, Some((0.0, 3.0)));
    let ids: Vec<u64> = win.iter().map(|i| i.id).collect();
    assert_eq!(ids, vec![1, 2], "visible note plus its off-screen link partner, nothing else");
    for w in &win {
        let f = full.iter().find(|i| i.id == w.id).unwrap();
        assert_eq!((w.link, w.legato_from), (f.link, f.legato_from));
    }
}

#[test]
fn dead_notes_show_no_free_link_points() {
    let (notes, times) = setup(&[(1, 50, 1.0, 2.0, None, Some(Technique::Dead)), (2, 52, 3.0, 4.0, None, None)]);
    let free = |id| link_points(&geo(), &notes, &times, &metrics(), Some(id)).iter().filter(|p| p.free).count();
    assert_eq!((free(1), free(2)), (0, 2));
}

#[test]
fn a_stroke_draws_note_rectangles_and_one_vertical_arrow_from_the_first_to_the_last_note() {
    let (mut notes, times) = setup(&[(1, 40, 1.0, 3.0, None, None), (2, 45, 1.1, 3.0, None, None), (3, 50, 1.2, 3.0, None, None)]);
    for n in &mut notes[..2] {
        n.grace_of = Some(fretscribe_core::GraceNote { main: 3, kind: fretscribe_core::GraceKind::StrokeDown, on_beat: true });
    }
    let g = glyphs(&notes, &times);
    assert_eq!(g.iter().filter(|g| matches!(g, Glyph::Note(..))).count(), 3);
    let arrows: Vec<_> = g.iter().filter(|g| matches!(g, Glyph::Link { kind: LinkKind::Stroke, .. })).collect();
    assert_eq!(arrows.len(), 1);
    let Glyph::Link { from_note, to_note, path, arrow_tip, .. } = arrows[0] else { unreachable!() };
    assert_eq!((*from_note, *to_note), (1, 3));
    assert_eq!(path[0].x, path[1].x);
    assert_eq!(path[0].x, rect_of(&g, 1).left());
    assert_eq!(path[0].y, rect_of(&g, 1).center().y);
    assert_eq!(*arrow_tip, Some(path[1]));
    assert_eq!(path[1].y, rect_of(&g, 3).center().y);
}

#[test]
fn the_stroke_arrow_is_hit_before_the_note_body_and_belongs_to_the_first_note_with_no_link_points() {
    let (mut notes, times) = setup(&[(1, 40, 1.0, 3.0, None, None), (2, 50, 1.2, 3.0, None, None)]);
    notes[0].grace_of = Some(fretscribe_core::GraceNote { main: 2, kind: fretscribe_core::GraceKind::StrokeUp, on_beat: true });
    let scene = layout(&geo(), &items(&notes, &times), &metrics());
    let at = scene.rects[&1].left_center() + vec2(0.0, -3.0 * H);
    assert_eq!(scene.hit(at, None, &metrics()), Some((1, HitZone::Arrow)));
    assert!(scene.link_points(Some(1)).is_empty() && scene.link_points(Some(2)).iter().all(|p| p.note_id == 2));
}

#[test]
fn the_editor_draws_strokes_with_a_common_start_or_a_common_width() {
    let stroke = |on_beat| fretscribe_core::GraceNote { main: 3, kind: fretscribe_core::GraceKind::StrokeDown, on_beat };
    for on_beat in [true, false] {
        let (mut notes, times) = setup(&[(1, 40, 1.0, 3.0, None, None), (2, 45, 1.1, 3.0, None, None), (3, 50, 1.2, 3.0, None, None)]);
        notes[..2].iter_mut().for_each(|n| n.grace_of = Some(stroke(on_beat)));
        let it = items(&notes, &times);
        let span = |id: u64| it.iter().find(|i| i.id == id).map(|i| (i.start_sec, i.end_sec)).unwrap();
        let (s1, s2, s3) = (span(1), span(2), span(3));
        if on_beat {
            assert!(s1 == s2 && s2 == s3);
            assert!((s1.0 - 1.0).abs() < 0.01 || s1.0 < it.iter().map(|i| i.end_sec).fold(f64::MAX, f64::min));
        } else {
            assert_eq!(s1, s2);
            assert_eq!(s1.1, s3.0);
            assert!(s3.1 > s3.0 && s1.0 < s1.1);
        }
    }
}
