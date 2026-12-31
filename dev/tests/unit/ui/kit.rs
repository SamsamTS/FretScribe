use super::*;
use egui::{
    Event, PointerButton,
    PointerButton::{Primary, Secondary},
};

/// Clicks `buttons` in turn, one frame each; whether the last one reads as a double click.
fn double_after(buttons: &[PointerButton]) -> bool {
    let ctx = egui::Context::default();
    ctx.on_begin_pass("click_buttons", std::sync::Arc::new(|ui: &mut Ui| track_clicks(ui.ctx())));
    let pos = egui::pos2(10.0, 10.0);
    let mut double = false;
    for (n, &button) in buttons.iter().enumerate() {
        let click = |pressed| Event::PointerButton { pos, button, pressed, modifiers: Default::default() };
        let input = egui::RawInput { time: Some(1.0 + 0.05 * n as f64), events: vec![Event::PointerMoved(pos), click(true), click(false)], ..Default::default() };
        let _ = ctx.run_ui(input, |ui| double = primary_double(ui.ctx()));
    }
    double
}

#[test]
fn only_two_primary_clicks_make_a_double_click() {
    assert!(double_after(&[Primary, Primary]));
    assert!(!double_after(&[Secondary, Primary]));
    assert!(!double_after(&[Primary, Secondary]));
}
