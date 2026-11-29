use egui::vec2;

use super::*;

#[test]
fn windows_build_is_read_in_any_language() {
    assert_eq!(parse_build("\r\nMicrosoft Windows [Version 10.0.19045.5011]\r\n"), Some(19045));
    assert_eq!(parse_build("Microsoft Windows [version 10.0.26100.1]"), Some(26100));
    assert_eq!(parse_build("nonsense"), None);
}

#[test]
fn the_bottom_border_stays_above_the_clipped_row() {
    let [left, right, bottom] = border(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 600.0)), 0.5);
    assert_eq!((left.width(), right.max.x, right.width()), (0.5, 900.0, 0.5));
    assert_eq!((bottom.min.y, bottom.max.y), (599.0, 599.5));
}
