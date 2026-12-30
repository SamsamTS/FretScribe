use std::collections::HashSet;

use egui::{pos2, vec2, Color32, Rect};

use super::*;

#[test]
fn the_edges_derive_from_the_accent_and_dead_notes_are_half_as_saturated() {
    let amber = Palette::new(Color32::from_rgb(0xF0, 0xAA, 0x3C), false);
    let near = |a: Color32, b: [u8; 3]| a.to_array().iter().zip(b).all(|(&x, y)| x.abs_diff(y) <= 1);
    assert!(near(amber.base, [0xF0, 0xAA, 0x3C]) && near(amber.light, [0xFF, 0xD9, 0x66]) && near(amber.dark, [0xBE, 0x7A, 0x0E]), "{amber:?}");
    let dead = Palette::new(amber.base, true);
    let spread = |c: Color32| c.r() - c.b();
    assert!(spread(dead.base).abs_diff(spread(amber.base) / 2) <= 2);
}

#[test]
fn stripes_are_45_degree_bands_anchored_to_the_time_origin() {
    let r = Rect::from_min_size(pos2(100.0, 0.0), vec2(80.0, 20.0));
    let bands = stripes(r, Rect::EVERYTHING, 0.0);
    let period = 18.0 * std::f32::consts::SQRT_2;
    for p in bands.iter().flatten() {
        let phase = (p.x + p.y).rem_euclid(period);
        assert!(r.expand(0.01).contains(*p) && (phase <= period / 2.0 + 0.01 || phase >= period - 0.01), "{p:?}");
    }
    // Touching notes share the pattern, and only the visible part is built.
    assert!(!bands.is_empty() && stripes(r, Rect::from_min_size(pos2(0.0, 0.0), vec2(50.0, 20.0)), 0.0).is_empty());
}

fn painted(h: f32) -> Built {
    use super::super::glyphs::{layout, GlyphItem};
    use crate::spectro::SpectroGeometry;
    use crate::view::{PitchView, TimelineView};
    let geo = SpectroGeometry { rect: Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 4.0 * h)), view: TimelineView::new(0.0, 100.0), pitch: PitchView { min_midi: 50.0, max_midi: 54.0 } };
    let item = |id, midi, at: f64, to| GlyphItem {
        id,
        midi,
        start_sec: at,
        end_sec: at + 1.0,
        link: to,
        legato_from: None,
        grace: false,
        technique: None,
        vibrato: false,
        ghost: false,
        pre_bend: None,
        stroke_main: None,
    };
    let items = [item(1, 51, 1.0, Some((2, LinkKind::Slide))), item(2, 52, 3.0, None)];
    let look = Look { selected: HashSet::new(), hovered: HashSet::new(), dimmed: HashSet::from([2]), opacity: 1.0 };
    build(&layout(&geo, &items, &geo.metrics()), &items, &geo.metrics(), (look, Color32::from_rgb(240, 170, 60), Rect::EVERYTHING), 0.0)
}

#[test]
fn shadows_lie_under_notes_and_thin_links_are_left_out() {
    let b = painted(20.0);
    assert_eq!(b.shadows.len(), 2);
    assert!(!b.notes.indices.is_empty() && !b.links.indices.is_empty() && !b.link_shadows.indices.is_empty());
    let alpha = |i: usize| match &b.shadows[i] {
        Shape::Rect(r) => r.fill.a(),
        _ => 0,
    };
    assert_eq!(alpha(1), alpha(0), "a repeat copy is opaque");
    let brightest = b.notes.vertices.iter().filter(|v| v.pos.x > 300.0 && v.color.a() == 255).map(|v| v.color.r()).max();
    assert!(brightest.is_some_and(|r| r < 220), "and darker: {brightest:?}");
    let thin = painted(4.0);
    assert!(thin.links.indices.is_empty() && !thin.notes.indices.is_empty());
}

#[test]
fn stripes_multiply_each_face_they_cross() {
    assert_eq!(multiply(Color32::from_rgb(200, 100, 0), Color32::from_rgb(255, 0, 0), 0.5), Color32::from_rgb(200, 50, 0));
    let face = [pos2(0.0, 0.0), pos2(10.0, 0.0), pos2(10.0, 10.0), pos2(0.0, 10.0)];
    let inside = within(vec![pos2(-5.0, 5.0), pos2(5.0, -5.0), pos2(15.0, 5.0), pos2(5.0, 15.0)], &face);
    assert!(inside.len() > 2 && inside.iter().all(|p| Rect::from_min_max(face[0], face[2]).expand(0.01).contains(*p)), "{inside:?}");
}

#[test]
fn a_name_shows_only_whole_and_uncovered() {
    let m = NoteMetrics::new(20.0);
    let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(40.0, 20.0));
    let text = Rect::from_min_max(pos2(12.0, 6.0), pos2(28.0, 14.0));
    let shows = |text, mark, link: &[Pos2]| name_shows(text, area, &m, mark, &[(Rect::from_points(link).expand(2.0), link)], 2.0);
    let away = [pos2(0.0, 19.0), pos2(40.0, 19.0)];
    assert!(shows(text, None, &away));
    assert!(!shows(text.expand(11.0), None, &away), "no room inside the margin");
    assert!(!shows(text, Some(Rect::from_min_size(pos2(2.0, 4.0), vec2(12.0, 8.0))), &away));
    assert!(!shows(text, None, &[pos2(0.0, 0.0), pos2(40.0, 20.0)]), "a link crosses it");
    assert!(shows(text, None, &[pos2(0.0, 0.0), pos2(9.0, 20.0)]));
}
