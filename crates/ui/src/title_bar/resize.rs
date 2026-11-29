//! Where the window resizes from: thin zones along its edges, longer ones at the corners.

use egui::{pos2, Rect, ResizeDirection};

pub const EDGE: f32 = 4.0;
pub const CORNER: f32 = 8.0;

/// Disjoint rectangles covering the edges of `window`: each corner is a square, the edges run between them.
/// None while the window's size is `fixed` (maximised or fullscreen).
pub fn zones(window: Rect, fixed: bool) -> impl Iterator<Item = (ResizeDirection, Rect)> {
    use ResizeDirection as D;
    let Rect { min, max } = window;
    let rect = |x0, y0, x1, y1| Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
    let (left, right) = (min.x + CORNER, max.x - CORNER);
    let (top, bottom) = (min.y + CORNER, max.y - CORNER);
    let zones = [
        (D::NorthWest, rect(min.x, min.y, left, top)),
        (D::North, rect(left, min.y, right, min.y + EDGE)),
        (D::NorthEast, rect(right, min.y, max.x, top)),
        (D::East, rect(max.x - EDGE, top, max.x, bottom)),
        (D::SouthEast, rect(right, bottom, max.x, max.y)),
        (D::South, rect(left, max.y - EDGE, right, max.y)),
        (D::SouthWest, rect(min.x, bottom, left, max.y)),
        (D::West, rect(min.x, top, min.x + EDGE, bottom)),
    ];
    zones.into_iter().filter(move |_| !fixed)
}

#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/ui/title_bar/resize.rs"]
mod tests;
