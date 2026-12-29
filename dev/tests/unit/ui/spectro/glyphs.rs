use egui::{pos2, vec2, Rect};
use fretscribe_core::{generate_measures, Legato, LegatoLink, TempoMap, TimeSignature};

use super::super::{hit_test, paint::style};
use super::*;
use crate::view::{PitchView, TimelineView};

const H: f32 = 20.0;

fn geo() -> SpectroGeometry {
    SpectroGeometry { rect: Rect::from_min_size(pos2(100.0, 50.0), vec2(800.0, 24.0 * H)), view: TimelineView::new(0.0, 100.0), pitch: PitchView { min_midi: 40.0, max_midi: 64.0 } }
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
    g.iter().find_map(|g| if let Glyph::Link { path, head, .. } = g { Some((path.clone(), head.map(|h| h[1]))) } else { None }).unwrap()
}

fn arc_of(g: &[Glyph]) -> Vec<Pos2> {
    g.iter().find_map(|g| if let Glyph::Link { kind: LinkKind::Legato, path, .. } = g { Some(path.clone()) } else { None }).unwrap()
}

fn near(a: Pos2, b: Pos2) {
    assert!(a.distance(b) < 0.5, "{a:?} != {b:?}");
}

fn mid_of_cubic(p0: Pos2, c1: Pos2, c2: Pos2, p3: Pos2) -> Pos2 {
    pos2((p0.x + 3.0 * c1.x + 3.0 * c2.x + p3.x) / 8.0, (p0.y + 3.0 * c1.y + 3.0 * c2.y + p3.y) / 8.0)
}

#[test]
fn metrics_follow_the_row_height_and_small_notes_lose_their_name() {
    let name = |w, h| label_visible(Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h)), &NoteMetrics::new(h));
    assert!(!name(80.0, 8.0) && !name(0.8 * H, H) && name(H, H));
    assert_eq!(metrics().height_px, H);
}

#[test]
fn a_note_has_no_minimum_width() {
    let (notes, times) = setup(&[(1, 52, 1.0, 2.0, None, None), (2, 52, 3.0, 3.005, None, None)]);
    let g = glyphs(&notes, &times);
    let a = rect_of(&g, 1);
    assert!((a.height() - H).abs() < 1e-3 && (a.center().y - geo().midi_to_y(52.0)).abs() < 1e-3);
    assert!(rect_of(&g, 2).width() < 1.0);
}

#[test]
fn a_link_source_is_a_band_about_as_wide_as_tall_and_its_left_edge_never_moves() {
    let (notes, times) = setup(&[(1, 52, 1.0, 1.05, Some(2), None), (2, 52, 3.0, 3.05, None, None)]);
    let g = glyphs(&notes, &times);
    assert!((rect_of(&g, 1).width() - H).abs() < 1e-3, "a square");
    assert!(rect_of(&g, 2).width() < H, "the destination keeps its real width");
    assert!((rect_of(&g, 1).left() - 200.0).abs() < 1e-3 && (rect_of(&g, 2).left() - 400.0).abs() < 1e-3);
}

#[test]
fn the_band_is_squished_to_half_the_way_to_the_destination_and_ignores_the_real_length() {
    let width = |dest: f64, end: f64| {
        let (notes, times) = setup(&[(1, 52, 1.0, end, Some(2), None), (2, 53, dest, dest + 1.0, None, None)]);
        rect_of(&glyphs(&notes, &times), 1).width()
    };
    let full = H;
    for (dest, expect) in [(1.25, 12.5), (1.125, 6.25), (1.5, 20.0), (3.0, full)] {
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
        assert_eq!(scene.hit(pos2(grace.left() + dx, grace.center().y)), Some((2, HitZone::LeftEdge)));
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
fn the_bend_of_the_construction_file() {
    // A 20 px note ending at (200, 60); the target starts at (260, 10..30).
    let view = TimelineView::new(0.0, 100.0);
    let geo = SpectroGeometry { rect: Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 80.0)), view, pitch: PitchView { min_midi: 49.5, max_midi: 53.5 } };
    let m = geo.metrics();
    let (notes, times) = setup(&[(1, 50, 1.6, 2.0, Some(2), Some(Technique::Bend)), (2, 52, 2.6, 3.4, None, None)]);
    let g = note_glyphs(&geo, &notes, &times, &m);
    near(rect_of(&g, 2).min, pos2(260.0, 20.0));
    near(rect_of(&g, 2).max, pos2(340.0, 40.0));
    let (path, tip) = link_of(&g);
    let start = rect_of(&g, 1).right_center();
    let tip = tip.unwrap();
    near(tip, pos2(270.0, 40.0));
    let stem = path[path.len() - 2];
    near(stem, tip + vec2(0.0, 5.0));
    near(path[0], start);
    near(path[12], mid_of_cubic(start, pos2((start.x + 270.0) / 2.0, start.y), pos2(270.0, start.y), stem));
    let Some(Glyph::Link { head: Some([a, _, b]), .. }) = g.iter().find(|g| matches!(g, Glyph::Link { .. })) else { panic!("head") };
    near(*a, tip + vec2(-5.0, 5.0));
    near(*b, tip + vec2(5.0, 5.0));
}

#[test]
fn the_name_of_the_target_of_an_on_the_beat_grace_note_sits_between_the_arriving_link_and_the_end() {
    use fretscribe_core::{GraceKind, GraceNote};
    let (mut notes, times) = setup(&[(1, 50, 1.0, 1.5, Some(2), Some(Technique::Slide)), (2, 55, 1.0, 3.0, None, None)]);
    notes[0].grace_of = Some(GraceNote { main: 2, kind: GraceKind::Appoggiatura, on_beat: false });
    let items = items(&notes, &times);
    let scene = layout(&geo(), &items, &metrics());
    let (area, rect) = (scene.name_area(2).unwrap(), scene.rects[&2]);
    let arrival = link_of(&scene.glyphs).0.last().unwrap().x;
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
fn a_legato_curve_is_built_on_the_triangle_and_bows_up_both_ways() {
    let (a, b) = (pos2(330.0, 20.0), pos2(350.0, 40.0));
    for path in [arc(a, b), arc(b, a)] {
        near(path[0], a);
        near(*path.last().unwrap(), b);
        near(path[12], mid_of_cubic(a, pos2(340.0, 20.0), pos2(350.0, 30.0), b));
    }
    assert_eq!(arc(a, pos2(350.0, 20.0)), vec![a, pos2(350.0, 20.0)], "a tie is a straight bar");
}

#[test]
fn anchors_lie_inside_the_note_and_links_thin_out_with_the_row() {
    let (mut notes, times) = setup(&[(1, 50, 1.0, 2.0, None, None), (2, 55, 2.0, 2.2, None, None)]);
    legato(&mut notes, 1, 1);
    let g = glyphs(&notes, &times);
    let path = arc_of(&g);
    near(path[0], rect_of(&g, 1).right_center() - vec2(H / 2.0, 0.0));
    near(*path.last().unwrap(), rect_of(&g, 2).left_center() + vec2(5.0, 0.0));
    assert_eq!((thickness(22.0), thickness(10.0), thickness(4.0)), (4.0, 2.0, 0.8));
}

#[test]
fn links_are_not_hit_and_edges_take_half_the_height_or_half_the_width() {
    let s = Some(Technique::Slide);
    let (notes, times) = setup(&[(1, 50, 1.0, 2.0, Some(2), s), (2, 55, 3.0, 4.0, None, None), (3, 45, 1.0, 1.1, None, None), (4, 40, 1.0, 1.02, None, None)]);
    let g = geo();
    let glyph = glyphs(&notes, &times);
    let at = |p| hit_test(&g, &notes, &times, p);
    let (r1, r2, r3, r4) = (rect_of(&glyph, 1), rect_of(&glyph, 2), rect_of(&glyph, 3), rect_of(&glyph, 4));
    let (path, _) = link_of(&glyph);
    assert_eq!(at(path[0].lerp(path[1], 0.5)), None);
    assert_eq!(at(r2.left_center() + vec2(9.0, 0.0)), Some((2, HitZone::LeftEdge)));
    assert_eq!(at(r2.left_center() + vec2(11.0, 0.0)), Some((2, HitZone::Body)));
    assert_eq!(at(r2.right_center() - vec2(9.0, 0.0)), Some((2, HitZone::RightEdge)));
    assert_eq!(at(r1.right_top() + vec2(-2.0, 1.0)), Some((1, HitZone::Body)), "the right edge of a link source is locked");
    assert_eq!(at(r3.left_center() + vec2(4.0, 0.0)), Some((3, HitZone::LeftEdge)));
    assert_eq!(at(r3.left_center() + vec2(6.0, 0.0)), Some((3, HitZone::RightEdge)), "half of a narrow note each");
    assert!(r4.width() < 2.5);
    assert_eq!(at(r4.center() + vec2(2.5, 0.0)), Some((4, HitZone::Body)), "too small to grab: picked around it");
    assert_eq!(at(pos2(900.0, 500.0)), None);
}

#[test]
fn edges_can_be_grabbed_a_few_pixels_past_the_ends_without_stealing_touching_notes() {
    let (notes, times) = setup(&[(1, 50, 1.0, 2.0, None, None), (2, 55, 5.0, 6.0, None, None), (3, 55, 6.0, 7.0, None, None)]);
    let g = geo();
    let glyph = glyphs(&notes, &times);
    let at = |p| hit_test(&g, &notes, &times, p);
    let r1 = rect_of(&glyph, 1);
    assert_eq!(at(r1.right_center() + vec2(3.0, 0.0)), Some((1, HitZone::RightEdge)));
    assert_eq!(at(r1.left_center() - vec2(3.0, 0.0)), Some((1, HitZone::LeftEdge)));
    assert_eq!(at(r1.right_center() + vec2(style::EDGE_OVERSHOOT_PX + 1.0, 0.0)), None);
    let r2 = rect_of(&glyph, 2);
    assert_eq!(at(r2.right_center() - vec2(2.0, 0.0)), Some((2, HitZone::RightEdge)));
}

#[test]
fn a_grace_note_keeps_its_length_and_the_legato_curve_to_its_main_note() {
    let (mut notes, times) = setup(&[(1, 50, 1.0, 1.04, None, None), (2, 52, 1.04, 2.0, None, None)]);
    notes[0].grace_of = Some(fretscribe_core::GraceNote { main: 2, kind: fretscribe_core::GraceKind::Acciaccatura, on_beat: false });
    legato(&mut notes, 1, 1);
    let g = glyphs(&notes, &times);
    assert!((rect_of(&g, 1).width() - 4.0).abs() < 0.5);
    assert!(g.iter().any(|g| matches!(g, Glyph::Link { kind: LinkKind::Legato, from_note: 1, to_note: 2, .. })));
}

#[test]
fn an_unlinked_grace_note_is_joined_to_its_main_note_until_a_slide_replaces_the_connector() {
    let (mut notes, times) = setup(&[(1, 50, 1.0, 1.04, None, None), (2, 52, 1.5, 2.0, None, None)]);
    notes[0].grace_of = Some(fretscribe_core::GraceNote { main: 2, kind: fretscribe_core::GraceKind::Acciaccatura, on_beat: false });
    let kinds = |notes: &[Note]| glyphs(notes, &times).iter().filter_map(|g| if let Glyph::Link { kind, .. } = g { Some(*kind) } else { None }).collect::<Vec<_>>();
    assert_eq!(kinds(&notes), [LinkKind::Dashed]);
    notes[0].link_to = Some(2);
    notes[0].technique = Some(Technique::Slide);
    assert_eq!(kinds(&notes), [LinkKind::Slide]);
    assert!(layout(&geo(), &items(&notes, &times), &metrics()).slide_targets.contains(&2));
    notes[0].technique = Some(Technique::ShiftSlide);
    assert!(layout(&geo(), &items(&notes, &times), &metrics()).slide_targets.is_empty());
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
fn a_stroke_draws_note_rectangles_and_one_vertical_arrow_from_the_first_to_the_last_note() {
    let (mut notes, times) = setup(&[(1, 40, 1.0, 3.0, None, None), (2, 45, 1.1, 3.0, None, None), (3, 50, 1.2, 3.0, None, None)]);
    for n in &mut notes[..2] {
        n.grace_of = Some(fretscribe_core::GraceNote { main: 3, kind: fretscribe_core::GraceKind::StrokeDown, on_beat: true });
    }
    let g = glyphs(&notes, &times);
    assert_eq!(g.iter().filter(|g| matches!(g, Glyph::Note(..))).count(), 3);
    let arrows: Vec<_> = g.iter().filter(|g| matches!(g, Glyph::Link { kind: LinkKind::Stroke, .. })).collect();
    assert_eq!(arrows.len(), 1);
    let Glyph::Link { from_note, to_note, path, head, .. } = arrows[0] else { unreachable!() };
    assert_eq!((*from_note, *to_note), (1, 3));
    assert_eq!(path[0].x, path[1].x);
    assert_eq!(path[0].x, rect_of(&g, 3).left() + rect_of(&g, 3).width().min(2.0 * H) / 4.0);
    assert_eq!(path[0].y, rect_of(&g, 1).center().y);
    assert_eq!(head.map(|h| h[1]), Some(path[1]));
    assert_eq!(path[1].y, rect_of(&g, 3).center().y);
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
        assert_eq!(s1, s2, "the stroke's notes share one width");
        assert!(s1.0 < s1.1 && s3.1 > s1.1);
        assert_eq!(s3.0, if on_beat { s1.0 } else { s1.1 });
    }
}
