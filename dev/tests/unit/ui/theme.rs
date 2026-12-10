use super::*;

#[test]
fn accent_round_trips_and_text_contrasts() {
    set_accent(Color32::from_rgb(10, 20, 30));
    assert_eq!(accent(), Color32::from_rgb(10, 20, 30));
    assert_eq!(accent_text_on(), Color32::WHITE);
    set_accent(DEFAULT_ACCENT);
    assert_ne!(accent_text_on(), Color32::WHITE);
}

#[test]
fn fonts_register_every_family() {
    let mut fonts = FontDefinitions::default();
    add_fonts(&mut fonts);
    for f in [medium(), mono()] {
        assert!(fonts.families.contains_key(&f));
    }
    assert_eq!(fonts.families[&FontFamily::Proportional][0], INTER);
}

fn ctx_at(ppp: f32) -> egui::Context {
    let ctx = egui::Context::default();
    install_fonts(&ctx);
    ctx.set_pixels_per_point(ppp);
    apply(&ctx);
    ctx
}

#[test]
fn popups_take_the_tokens_at_every_scale() {
    for ppp in [1.0, 1.25, 1.5, 2.0] {
        let ctx = ctx_at(ppp);
        let mut height = 0.0;
        for _ in 0..2 {
            let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
                height = crate::kit::item("Split measure").show_response(ui).0.rect.height();
            });
        }
        let style = ctx.global_style();
        let v = &style.visuals;
        assert_eq!((v.window_fill, v.window_stroke.color, v.menu_corner_radius), (POPUP_BG, POPUP_BORDER, CornerRadius::same(POPUP_RADIUS)));
        assert_eq!(v.popup_shadow, POPUP_SHADOW);
        let whole = |pt: f32| ((pt * ppp) - (pt * ppp).round()).abs() < 0.02;
        assert!(whole(v.window_stroke.width) && whole(dialog_frame(&ctx).stroke.width), "ppp {ppp}");
        assert!((height - px(&ctx, ITEM_H)).abs() < 0.02 && whole(height), "ppp {ppp}: item {height}");
    }
}

#[test]
fn scale_change_reapplies() {
    let ctx = ctx_at(1.0);
    ctx.set_pixels_per_point(1.5);
    let _ = ctx.run_ui(egui::RawInput::default(), |_| {});
    assert!((ctx.global_style().visuals.window_stroke.width * 1.5 - 2.0).abs() < 1e-3);
}

