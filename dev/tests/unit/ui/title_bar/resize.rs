use egui::{pos2, vec2, Pos2, Rect, ResizeDirection as D};

use super::*;

fn window() -> Rect {
    Rect::from_min_size(Pos2::ZERO, vec2(900.0, 600.0))
}

fn hit(pos: Pos2, fixed: bool) -> Option<D> {
    zones(window(), fixed).find(|z| z.1.contains(pos)).map(|z| z.0)
}

#[test]
fn edges_and_corners() {
    for (x, y, want) in [
        (450.0, 1.0, D::North),
        (450.0, 599.0, D::South),
        (1.0, 300.0, D::West),
        (899.0, 300.0, D::East),
        (1.0, 1.0, D::NorthWest),
        (899.0, 1.0, D::NorthEast),
        (1.0, 599.0, D::SouthWest),
        (899.0, 599.0, D::SouthEast),
        (7.0, 6.0, D::NorthWest),
        (894.0, 593.0, D::SouthEast),
    ] {
        assert_eq!(hit(pos2(x, y), false), Some(want), "at {x}, {y}");
    }
}

#[test]
fn the_zones_are_thin() {
    for p in [pos2(450.0, EDGE + 1.0), pos2(EDGE + 1.0, 300.0), pos2(CORNER + 1.0, CORNER), pos2(450.0, 300.0)] {
        assert_eq!(hit(p, false), None, "at {p:?}");
    }
}

#[test]
fn none_when_maximized_or_fullscreen() {
    for p in [pos2(450.0, 1.0), pos2(899.0, 1.0), pos2(1.0, 599.0)] {
        assert_eq!(hit(p, true), None);
    }
}
