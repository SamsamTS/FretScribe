use egui::epaint::{RectShape, TextShape};
use egui::{CentralPanel, Event, Key, PointerButton, Pos2, RawInput, Rect, Shape};

use super::*;
use crate::kit;

const SCREEN: Rect = Rect { min: Pos2::ZERO, max: Pos2 { x: 900.0, y: 600.0 } };

struct H {
    ctx: Context,
    time: f64,
    shapes: Vec<Shape>,
}

impl H {
    fn new(ppp: f32) -> Self {
        let ctx = Context::default();
        theme::install_fonts(&ctx);
        kit::install(&ctx);
        ctx.set_pixels_per_point(ppp);
        theme::apply(&ctx);
        ctx.global_style_mut(|s| s.interaction.tooltip_delay = f32::INFINITY);
        Self { ctx, time: 0.0, shapes: Vec::new() }
    }

    fn frame(&mut self, events: Vec<Event>, mut f: impl FnMut(&mut Ui)) {
        self.time += 0.1;
        let raw = RawInput { screen_rect: Some(SCREEN), time: Some(self.time), events, ..Default::default() };
        let out = self.ctx.run_ui(raw, |ui| {
            CentralPanel::default().show(ui, |ui| f(ui));
        });
        fn flat(s: Shape, out: &mut Vec<Shape>) {
            match s {
                Shape::Vec(v) => v.into_iter().for_each(|s| flat(s, out)),
                s => out.push(s),
            }
        }
        self.shapes.clear();
        for c in out.shapes {
            flat(c.shape, &mut self.shapes);
        }
    }

    fn settle(&mut self, mut f: impl FnMut(&mut Ui)) {
        for _ in 0..3 {
            self.frame(Vec::new(), &mut f);
        }
    }

    fn click(&mut self, at: Pos2, mut f: impl FnMut(&mut Ui)) {
        self.frame(vec![Event::PointerMoved(at)], &mut f);
        let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        self.frame(vec![button(true)], &mut f);
        self.frame(vec![button(false)], &mut f);
        self.settle(f);
    }

    fn key(&mut self, key: Key, mut f: impl FnMut(&mut Ui)) {
        self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }], &mut f);
        self.settle(f);
    }

    fn rects(&self) -> Vec<&RectShape> {
        self.shapes.iter().filter_map(|s| if let Shape::Rect(r) = s { Some(r) } else { None }).collect()
    }

    fn text(&self, needle: &str) -> Option<&TextShape> {
        self.shapes.iter().find_map(|s| match s {
            Shape::Text(t) if t.galley.text() == needle => Some(t),
            _ => None,
        })
    }

    fn popup_frames(&self) -> Vec<Rect> {
        self.rects().into_iter().filter(|r| r.fill == theme::POPUP_BG && r.stroke.color == theme::POPUP_BORDER).map(|r| r.rect).collect()
    }
}

fn anchor_id() -> Id {
    Id::unique("test_menu")
}

/// A button at `at` opening a menu with `items`; returns nothing, the test reads the shapes.
fn menu_ui(at: Pos2, items: &'static [&'static str]) -> impl FnMut(&mut Ui) {
    move |ui: &mut Ui| {
        let r = ui.put(Rect::from_min_size(at, vec2(80.0, 30.0)), egui::Button::new("Open"));
        if r.clicked() {
            toggle(ui.ctx(), anchor_id());
        }
        menu(ui, anchor_id(), &r, false, 0.0, |ui| {
            for (i, t) in items.iter().enumerate() {
                let it = item(t);
                let it = match i {
                    1 => it.selected(true),
                    2 => it.enabled(false),
                    3 => it.danger().shortcut("Del"),
                    _ => it,
                };
                it.show(ui);
            }
        });
    }
}

const ITEMS: &[&str] = &["Insert measure here", "Split measure", "Merge with previous", "Delete measure"];

#[test]
fn a_menu_has_the_popup_frame_and_item_states() {
    for ppp in [1.0, 1.25] {
        let mut h = H::new(ppp);
        let ui = menu_ui(pos2(20.0, 20.0), ITEMS);
        let mut ui = ui;
        h.settle(&mut ui);
        h.click(pos2(40.0, 30.0), &mut ui);
        let frames = h.popup_frames();
        assert_eq!(frames.len(), 1, "ppp {ppp}");
        let frame = h.rects().into_iter().find(|r| r.fill == theme::POPUP_BG).unwrap();
        assert_eq!(frame.corner_radius, CornerRadius::same(theme::POPUP_RADIUS));
        assert!((frame.stroke.width - px(&h.ctx, 1.0)).abs() < 1e-4);
        let first = h.text(ITEMS[0]).unwrap().pos;
        h.frame(vec![Event::PointerMoved(first + vec2(4.0, 2.0))], &mut ui);
        h.settle(&mut ui);
        let fills: Vec<Color32> = h.rects().iter().filter(|r| (r.rect.height() - px(&h.ctx, theme::ITEM_H)).abs() < 0.1).map(|r| r.fill).collect();
        assert!(fills.contains(&theme::ITEM_HOVER), "hover: {fills:?}");
        assert!(fills.contains(&theme::item_selected()), "selected");
        let color = |t: &str| h.text(t).unwrap().fallback_color;
        assert_eq!(color(ITEMS[0]), theme::TEXT);
        assert_eq!(color(ITEMS[3]), theme::ERROR);
        assert_ne!(color(ITEMS[2]), theme::TEXT, "disabled is faded");
        assert_eq!(color("Del"), theme::HINT);
    }
}

#[test]
fn a_menu_is_as_wide_as_its_current_items() {
    let width = |h: &mut H, items: &'static [&'static str]| {
        let mut ui = menu_ui(pos2(20.0, 20.0), items);
        h.settle(&mut ui);
        h.popup_frames().first().map(|r| r.width())
    };
    const SHORT: &[&str] = &["Cut", "Copy", "Paste", "Delete"];
    const LONG: &[&str] = &["Hammer-on / pull-off from previous note", "Copy", "Paste", "Delete"];
    let fresh = |items| {
        let mut h = H::new(1.0);
        h.click(pos2(40.0, 30.0), menu_ui(pos2(20.0, 20.0), items));
        width(&mut h, items).unwrap()
    };
    let (short, long) = (fresh(SHORT), fresh(LONG));
    assert!(long > short && short >= 180.0);
    let mut h = H::new(1.0);
    h.click(pos2(40.0, 30.0), menu_ui(pos2(20.0, 20.0), LONG));
    assert_eq!(width(&mut h, LONG), Some(long));
    assert_eq!(width(&mut h, SHORT), Some(short));
    assert_eq!(width(&mut h, LONG), Some(long));
}

/// A popup of a fixed row and items under it, bounded to the row when `bound`; its frame width after
/// opening, closing and opening it again.
fn reopened_width(bound: bool) -> (f32, f32) {
    let id = Id::unique("reopen");
    let mut f = |ui: &mut Ui| {
        let r = ui.put(Rect::from_min_size(pos2(20.0, 20.0), vec2(80.0, 30.0)), egui::Button::new("Open"));
        if r.clicked() {
            toggle(ui.ctx(), id);
        }
        popup(ui, id, &r, false, |ui| {
            ui.allocate_exact_size(vec2(150.0, 30.0), Sense::hover());
            if bound {
                ui.set_max_width(ui.min_rect().width());
            }
            for i in 0..3 {
                item(&format!("+{i}.0 ms")).shortcut("14%").show(ui);
            }
        });
    };
    let mut h = H::new(1.0);
    h.click(pos2(40.0, 30.0), &mut f);
    let first = h.popup_frames()[0].width();
    h.click(pos2(40.0, 30.0), &mut f);
    h.click(pos2(40.0, 30.0), &mut f);
    (first, h.popup_frames()[0].width())
}

#[test]
fn a_bounded_popup_keeps_its_width_when_reopened() {
    let (first, again) = reopened_width(true);
    assert!(first < 200.0 && (again - first).abs() < 0.5, "{first} {again}");
}

/// A parent popup with a button that opens a child popup.
fn nested(ui: &mut Ui) {
    let parent = Id::unique("parent");
    let child = Id::unique("child");
    let r = ui.put(Rect::from_min_size(pos2(20.0, 20.0), vec2(80.0, 30.0)), egui::Button::new("Parent"));
    if r.clicked() {
        toggle(ui.ctx(), parent);
    }
    popup(ui, parent, &r, false, |ui| {
        let r = ui.button("Child");
        if r.clicked() {
            toggle(ui.ctx(), child);
        }
        popup(ui, child, &r, false, |ui| {
            ui.label("inside the child");
        });
    });
}

#[test]
fn the_stack_closes_from_the_top() {
    let (parent, child) = (Id::unique("parent"), Id::unique("child"));
    let mut h = H::new(1.0);
    h.settle(nested);
    h.click(pos2(40.0, 30.0), nested);
    assert!(is_open(&h.ctx, parent));
    let child_button = h.text("Child").unwrap().pos + vec2(4.0, 4.0);
    h.click(child_button, nested);
    assert!(is_open(&h.ctx, parent) && is_open(&h.ctx, child), "a child keeps its parent open");
    let inside = h.text("inside the child").unwrap().pos + vec2(4.0, 4.0);
    h.click(inside, nested);
    assert!(is_open(&h.ctx, parent) && is_open(&h.ctx, child), "a click in the child keeps both");
    h.key(Key::Escape, nested);
    assert!(is_open(&h.ctx, parent) && !is_open(&h.ctx, child), "Escape closes the topmost only");
    h.click(child_button, nested);
    h.click(pos2(600.0, 500.0), nested);
    assert!(!any_open(&h.ctx), "an outside click closes the whole stack");
}

#[test]
fn popups_stay_inside_the_window() {
    let mut h = H::new(1.0);
    let mut ui = menu_ui(pos2(860.0, 580.0), ITEMS);
    h.settle(&mut ui);
    h.click(pos2(870.0, 590.0), &mut ui);
    let frame = h.popup_frames()[0];
    assert!(SCREEN.expand(0.5).contains_rect(frame), "{frame:?}");
}

fn modal_ui<'a>(buttons: &'static [Btn<'static>], picked: &'a mut Option<Option<usize>>) -> impl FnMut(&mut Ui) + 'a {
    move |ui: &mut Ui| {
        let (p, ()) = Modal::new("Title", buttons).show(ui.ctx(), "test", |ui| {
            ui.label("Body");
        });
        if p.is_some() {
            *picked = Some(p);
        }
    }
}

#[test]
fn modal_keys_map_to_default_and_cancel() {
    const SAVE: [Btn; 3] = [Btn::cancel(), Btn::new("Discard", "trash", ButtonKind::Secondary), Btn::new("Save", "save", ButtonKind::Primary)];
    const DELETE: [Btn; 2] = [Btn::cancel(), Btn::new("Delete", "trash", ButtonKind::Destructive)];
    for (buttons, enter) in [(&SAVE[..], 2), (&DELETE[..], 0)] {
        let buttons: &'static [Btn<'static>] = buttons;
        for (key, want) in [(Key::Enter, enter), (Key::Escape, 0)] {
            let mut h = H::new(1.25);
            let mut picked = None;
            h.settle(modal_ui(buttons, &mut picked));
            h.key(key, modal_ui(buttons, &mut picked));
            assert_eq!(picked, Some(Some(want)), "{key:?}");
        }
    }
    let mut h = H::new(1.0);
    let mut picked = None;
    h.settle(modal_ui(&SAVE, &mut picked));
    assert!(h.rects().iter().any(|r| r.fill == theme::SCRIM), "scrim");
    assert!(h.rects().iter().any(|r| r.fill == theme::DIALOG_BG && r.corner_radius == CornerRadius::same(theme::DIALOG_RADIUS)), "dialog frame");
    assert!(h.rects().iter().any(|r| r.fill == theme::accent()), "primary button");
}

#[test]
fn the_key_that_opens_a_modal_does_not_answer_it() {
    const SAVE: [Btn; 2] = [Btn::cancel(), Btn::new("Save", "save", ButtonKind::Primary)];
    let mut h = H::new(1.0);
    let mut picked = None;
    h.key(Key::Enter, modal_ui(&SAVE, &mut picked));
    assert_eq!(picked, None);
}

#[test]
fn a_modal_keeps_its_buttons_in_place_when_the_body_shrinks() {
    const CANCEL: [Btn; 1] = [Btn::cancel()];
    let mut h = H::new(1.0);
    let dialog = |h: &H| h.rects().iter().find(|r| r.fill == theme::DIALOG_BG).map(|r| r.rect);
    let modal = |lines: usize| {
        move |ui: &mut Ui| {
            Modal::new("Title", &CANCEL).show(ui.ctx(), "shrink", |ui| (0..lines).for_each(|i| drop(ui.label(format!("Line {i}")))));
        }
    };
    h.settle(modal(6));
    let tall = dialog(&h);
    h.settle(modal(1));
    assert!(tall.is_some());
    assert_eq!(dialog(&h), tall);
}

#[test]
fn shortcuts_are_split_from_tooltips() {
    assert_eq!(split_keys("New tab (Ctrl+N)"), ("New tab", "Ctrl+N"));
    assert_eq!(split_keys("Play / pause (Space)"), ("Play / pause", "Space"));
    assert_eq!(split_keys("Dead note (X)"), ("Dead note", "X"));
    assert_eq!(split_keys("Solo (Alt+click: exclusive)"), ("Solo (Alt+click: exclusive)", ""));
    assert_eq!(split_keys("Volume (scroll to change)"), ("Volume (scroll to change)", ""));
}

#[test]
fn overlay_painters_stay_under_a_modal() {
    const MARK: Color32 = Color32::from_rgb(1, 2, 3);
    const CANCEL: [Btn; 1] = [Btn::cancel()];
    let mut h = H::new(1.0);
    let mut picked = None;
    let mut ui_fn = |ui: &mut Ui| {
        overlay_painter(ui.ctx(), Order::Foreground, Id::unique("test_seek")).rect_filled(Rect::from_min_size(pos2(400.0, 0.0), vec2(2.0, 600.0)), 0.0, MARK);
        modal_ui(&CANCEL, &mut picked)(ui);
    };
    h.settle(&mut ui_fn);
    let at = |fill: Color32| h.shapes.iter().position(|s| matches!(s, Shape::Rect(r) if r.fill == fill)).unwrap();
    assert!(at(MARK) < at(theme::SCRIM), "the seek line is drawn under the scrim");
    assert!(modal_shown(&h.ctx));
}

#[test]
fn an_anchored_modal_keeps_its_size() {
    const CANCEL: [Btn; 1] = [Btn::cancel()];
    let mut h = H::new(1.0);
    let (mut text, mut on) = (String::from("1"), true);
    let mut f = |ui: &mut Ui| {
        Modal::new("Exact", &CANCEL).anchor(Rect::from_min_size(pos2(300.0, 200.0), vec2(40.0, 10.0))).show(ui.ctx(), "grow", |ui| {
            ui.horizontal(|ui| drop(input(ui, &mut text, ui.available_width())));
            checkbox(ui, &mut on, "lock");
        });
    };
    let mut sizes = Vec::new();
    for _ in 0..5 {
        h.frame(Vec::new(), &mut f);
        sizes.extend(h.rects().iter().find(|r| r.fill == theme::DIALOG_BG).map(|r| r.rect));
    }
    assert!(sizes.len() >= 3 && sizes.windows(2).all(|w| w[0] == w[1]), "{sizes:?}");
}

impl H {
    fn double_click(&mut self, at: Pos2, mut f: impl FnMut(&mut Ui)) {
        self.frame(vec![Event::PointerMoved(at)], &mut f);
        let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        for pressed in [true, false, true, false] {
            self.frame(vec![button(pressed)], &mut f);
        }
        self.settle(f);
    }
}

#[test]
fn double_click_resets_dropdowns_and_numbers() {
    let mut h = H::new(1.0);
    let (mut picked, mut speed, mut capo, mut dragged) = (2, 0.5_f32, 3_u8, 7_u8);
    let items: Vec<String> = ["a", "b", "c"].map(str::to_owned).to_vec();
    let mut centres = [Pos2::ZERO; 4];
    let mut ui_fn = |ui: &mut Ui, picked: &mut usize, speed: &mut f32, capo: &mut u8, dragged: &mut u8, centres: &mut [Pos2; 4]| {
        let (r, i) = kit::Field::new(&items[*picked], "pick").reset(0).dropdown(ui, "test_pick", &items, Some(*picked));
        centres[0] = r.rect.center();
        *picked = i.unwrap_or(*picked);
        ui.add_space(200.0);
        let scale = kit::Scale { range: 0.25..=1.5, default: 1.0, step: 0.05, log: false };
        centres[1] = kit::Field::new("speed", "speed").width(80.0).slider(ui, "test_speed", speed, "", "", scale).rect.center();
        ui.add_space(100.0);
        let r = ui.add(egui::Label::new("capo").sense(egui::Sense::click()));
        kit::reset_on_double_click(ui, &r, capo, 0);
        centres[2] = r.rect.center();
        let r = ui.add(egui::DragValue::new(dragged));
        kit::reset_on_double_click(ui, &r, dragged, 1);
        centres[3] = r.rect.center();
    };
    h.settle(|ui| ui_fn(ui, &mut picked, &mut speed, &mut capo, &mut dragged, &mut centres));
    for at in 0..4 {
        let p = centres[at];
        h.double_click(p, |ui| ui_fn(ui, &mut picked, &mut speed, &mut capo, &mut dragged, &mut centres));
        assert!(h.popup_frames().is_empty(), "control {at} leaves no popup open");
    }
    h.click(Pos2::new(800.0, 500.0), |ui| ui_fn(ui, &mut picked, &mut speed, &mut capo, &mut dragged, &mut centres));
    assert_eq!((picked, speed, capo, dragged), (0, 1.0, 0, 1));
}
