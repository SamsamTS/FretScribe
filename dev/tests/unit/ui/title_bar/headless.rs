//! Drives the bar through egui frames with synthetic input, at 100% and 200%.

use egui::{pos2, vec2, CentralPanel, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Sense, ViewportCommand as Cmd, ViewportId, ViewportInfo};

use super::*;
use crate::tabs::TabList;

const SIZE: egui::Vec2 = vec2(900.0, 600.0);
/// Where things are at 900 pt: tabs start at 40, and are 220 wide when there are two, 196.7 when three.
const TAB_0: Pos2 = pos2(100.0, 24.0);
const TAB_1: Pos2 = pos2(280.0, 24.0);
const CAPTION_CLOSE: Pos2 = pos2(877.0, 20.0);
const MAXIMIZE: Pos2 = pos2(831.0, 20.0);
const MINIMIZE: Pos2 = pos2(785.0, 20.0);

struct Harness {
    ctx: Context,
    scale: f32,
    size: egui::Vec2,
    repaint_delay: std::time::Duration,
    tabs: TabList<String>,
    maximized: bool,
    fullscreen: bool,
    time: f64,
    commands: Vec<Cmd>,
    /// Whether anything under the bar's resize zones was clicked or hovered.
    below_touched: bool,
    texts: Vec<(String, Rect)>,
}

impl Harness {
    fn new(scale: f32, count: usize) -> Self {
        let mut tabs = TabList::new("Tab 0".to_owned());
        for i in 1..count {
            tabs.add(format!("Tab {i}"));
        }
        let first = tabs.iter().next().map(|t| t.0);
        tabs.select(first.expect("a tab"));
        let mut h = Self {
            ctx: Context::default(),
            scale,
            size: SIZE,
            repaint_delay: Default::default(),
            tabs,
            maximized: false,
            fullscreen: false,
            time: 0.0,
            commands: Vec::new(),
            below_touched: false,
            texts: Vec::new(),
        };
        crate::theme::install_fonts(&h.ctx);
        crate::kit::install(&h.ctx);
        crate::theme::apply(&h.ctx);
        h.ctx.global_style_mut(|s| s.interaction.tooltip_delay = f32::INFINITY);
        h.frame(Vec::new());
        h.frame(Vec::new());
        h.commands.clear();
        h
    }

    fn ids(&self) -> Vec<TabId> {
        self.tabs.iter().map(|t| t.0).collect()
    }

    fn frame(&mut self, events: Vec<Event>) -> Vec<TabEvent> {
        self.time += 0.05;
        let mut viewport = ViewportInfo { maximized: Some(self.maximized), fullscreen: Some(self.fullscreen), focused: Some(true), ..Default::default() };
        viewport.native_pixels_per_point = Some(self.scale);
        let modifiers = events.iter().find_map(|e| if let Event::Key { modifiers, .. } = e { Some(Event::ModifiersChanged(*modifiers)) } else { None });
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.time),
            viewports: [(ViewportId::ROOT, viewport)].into_iter().collect(),
            events: modifiers.into_iter().chain(events).collect(),
            ..Default::default()
        };
        let items: Vec<(TabId, String)> = self.tabs.iter().map(|(id, t)| (id, t.clone())).collect();
        let active = self.tabs.active_id();
        let (mut out, mut touched) = (Vec::new(), false);
        let full = self.ctx.run_ui(raw, |ui| {
            let items: Vec<TabItem> = items.iter().map(|(id, t)| TabItem { id: *id, title: t, tooltip: t, unsaved: false }).collect();
            out = show(ui, "App", &items, active);
            CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
                let r = ui.interact(ui.max_rect(), ui.scope_id().with("below"), Sense::click_and_drag());
                touched = r.hovered() || r.is_pointer_button_down_on();
            });
        });
        self.below_touched = touched;
        self.repaint_delay = full.viewport_output[&ViewportId::ROOT].repaint_delay;
        self.texts =
            full.shapes.iter().filter_map(|s| if let egui::Shape::Text(t) = &s.shape { Some((t.galley.text().to_owned(), t.visual_bounding_rect().intersect(s.clip_rect))) } else { None }).collect();
        self.commands.extend(full.viewport_output[&ViewportId::ROOT].commands.iter().filter(|c| !matches!(c, Cmd::Title(_))).cloned());
        out
    }

    fn mouse(&mut self, pos: Pos2) -> Vec<TabEvent> {
        self.frame(vec![Event::PointerMoved(pos)])
    }

    fn button(&mut self, pos: Pos2, button: PointerButton, pressed: bool) -> Vec<TabEvent> {
        self.frame(vec![Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }])
    }

    fn click_with(&mut self, pos: Pos2, button: PointerButton) -> Vec<TabEvent> {
        let mut out = self.mouse(pos);
        out.extend(self.mouse(pos));
        out.extend(self.button(pos, button, true));
        out.extend(self.button(pos, button, false));
        // Past the double click delay.
        self.time += 1.0;
        out
    }

    fn click(&mut self, pos: Pos2) -> Vec<TabEvent> {
        self.click_with(pos, PointerButton::Primary)
    }

    /// Presses at `from` and moves to `to` without releasing.
    fn press_move(&mut self, from: Pos2, to: Pos2) -> Vec<TabEvent> {
        let mut out = self.mouse(from);
        out.extend(self.mouse(from));
        out.extend(self.button(from, PointerButton::Primary, true));
        for i in 1..=8 {
            out.extend(self.mouse(from + (to - from) * (i as f32 / 8.0)));
        }
        out
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) -> Vec<TabEvent> {
        self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }])
    }

    fn text(&self, text: &str) -> Option<Rect> {
        self.texts.iter().find(|t| t.0 == text && t.1.is_positive()).map(|t| t.1)
    }
}

const SCALES: [f32; 2] = [1.0, 2.0];

#[test]
fn many_tabs_keep_the_active_one_plus_drag_area_and_captions() {
    for scale in SCALES {
        let mut h = Harness::new(scale, 20);
        let ids = h.ids();
        for &id in [ids[19], ids[0], ids[10]].iter() {
            h.tabs.select(id);
            h.frame(Vec::new());
            h.frame(Vec::new());
            let name = h.tabs.active().clone();
            let right = SIZE.x - 3.0 * CAPTION_W - DRAG_MIN_W;
            let at = h.text(&name).expect("the active tab shows");
            assert!(at.left() >= ICON_W && at.right() <= right, "{name} at {at:?}");
        }
        // `+` after the strip, then the drag area, then the captions.
        let right = SIZE.x - 3.0 * CAPTION_W - DRAG_MIN_W;
        assert!(h.click(pos2(right - 18.0, 23.0)).contains(&TabEvent::New));
        h.press_move(pos2(right + DRAG_MIN_W / 2.0, 20.0), pos2(right, 80.0));
        assert_eq!(h.commands, [Cmd::StartDrag]);
        h.commands.clear();
        h.click(CAPTION_CLOSE);
        assert_eq!(h.commands, [Cmd::Close]);
    }
}

#[test]
fn wheel_scrolls_the_strip() {
    let mut h = Harness::new(1.0, 20);
    assert!(h.text("Tab 12").is_none());
    h.mouse(TAB_1);
    h.frame(vec![Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, -1000.0),
        modifiers: Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
    }]);
    for _ in 0..30 {
        h.frame(Vec::new());
    }
    assert!(h.text("Tab 12").is_some());
}

#[test]
fn arrows_show_on_overflow_and_scroll_the_strip() {
    const LEFT: Pos2 = pos2(56.0, 23.0);
    const RIGHT: Pos2 = pos2(614.0, 23.0);
    let mut h = Harness::new(1.0, 20);
    let first = h.text("Tab 0").expect("the first tab").left();
    assert!(h.text("Tab 6").is_none());
    for _ in 0..3 {
        assert!(h.click(RIGHT).is_empty());
    }
    h.frame(Vec::new());
    assert!(h.text("Tab 0").is_none() && h.text("Tab 6").is_some(), "one tab per click");
    // Held, it goes on.
    h.mouse(RIGHT);
    h.button(RIGHT, PointerButton::Primary, true);
    for _ in 0..80 {
        h.frame(Vec::new());
    }
    h.button(RIGHT, PointerButton::Primary, false);
    assert!(h.text("Tab 19").is_some());
    for _ in 0..25 {
        h.click(LEFT);
    }
    h.frame(Vec::new());
    assert_eq!(h.text("Tab 0").map(|r| r.left()), Some(first));
    assert!(h.commands.is_empty(), "an arrow moved the window");
    // With room for every tab there are no arrows: the first one starts after the icon.
    assert_eq!(Harness::new(1.0, 2).text("Tab 0").map(|r| r.left() + 32.0), Some(first));
}

#[test]
fn clicks_on_tabs() {
    for scale in SCALES {
        let mut h = Harness::new(scale, 2);
        let ids = h.ids();
        assert_eq!(h.click(TAB_1), [TabEvent::Select(ids[1])]);
        assert_eq!(h.click_with(TAB_1, PointerButton::Middle), [TabEvent::Close(ids[1])]);
        // The close button of the first tab, without selecting anything.
        h.tabs.select(ids[0]);
        h.frame(Vec::new());
        assert_eq!(h.click(pos2(ICON_W + 220.0 - 17.0, 23.0)), [TabEvent::Close(ids[0])]);
        assert_eq!(h.click(pos2(ICON_W + 3.0 * 220.0 + 18.0, 23.0)), []);
        assert!(h.commands.is_empty(), "{:?}", h.commands);
    }
}

#[test]
fn context_menu_closes_the_tabs_to_the_right() {
    let mut h = Harness::new(1.0, 3);
    let ids = h.ids();
    h.click_with(TAB_0, PointerButton::Secondary);
    h.frame(Vec::new());
    let item = h.text("Close tabs to the right").expect("the menu");
    assert!(h.click(item.center()).contains(&TabEvent::CloseRight(ids[0])));
}

#[test]
fn dragging_a_tab_reorders_without_moving_the_window() {
    for scale in SCALES {
        let mut h = Harness::new(scale, 3);
        let ids = h.ids();
        let events = h.press_move(TAB_0, TAB_1 + vec2(40.0, 0.0));
        assert!(events.contains(&TabEvent::Move(ids[0], 1)), "{events:?}");
        h.button(TAB_1, PointerButton::Primary, false);
        assert!(h.commands.is_empty(), "{:?}", h.commands);
    }
}

#[test]
fn dragging_from_a_button_does_not_move_the_window() {
    let mut h = Harness::new(1.0, 3);
    for from in [CAPTION_CLOSE, MAXIMIZE, MINIMIZE, pos2(648.0, 23.0)] {
        h.press_move(from, from + vec2(-5.0, 100.0));
        h.button(from, PointerButton::Primary, false);
        h.time += 1.0;
    }
    assert!(h.commands.is_empty(), "{:?}", h.commands);
}

#[test]
fn drag_area_moves_and_double_click_maximizes() {
    let free = pos2(740.0, 20.0);
    for scale in SCALES {
        let mut h = Harness::new(scale, 1);
        for _ in 0..2 {
            h.mouse(free);
            h.button(free, PointerButton::Primary, true);
            h.button(free, PointerButton::Primary, false);
        }
        assert_eq!(h.commands, [Cmd::Maximized(true)]);
        h.commands.clear();
        h.time += 1.0;
        h.press_move(free, free + vec2(-60.0, 40.0));
        assert_eq!(h.commands, [Cmd::StartDrag]);
    }
}

#[test]
fn nothing_stays_held_or_hovered_after_the_system_takes_the_pointer() {
    // From the drag area and from a resize zone lying over a tab; the release never comes.
    for (from, to) in [(pos2(740.0, 20.0), pos2(700.0, 60.0)), (pos2(450.0, 1.0), pos2(450.0, 30.0))] {
        let mut h = Harness::new(1.0, 3);
        // One move: the system owns the pointer from here.
        h.mouse(from);
        h.mouse(from);
        h.button(from, PointerButton::Primary, true);
        if h.commands.is_empty() {
            h.mouse(to);
        }
        assert_eq!(h.commands.len(), 1, "{:?}", h.commands);
        h.frame(Vec::new());
        h.ctx.input(|i| assert!(!i.pointer.any_down() && i.pointer.hover_pos().is_none()));
        assert!(h.ctx.dragged_id().is_none() && !h.below_touched);
        h.time += 1.0;
        // The next clicks work, also with the release winit sends on Windows.
        h.button(to, PointerButton::Primary, false);
        h.commands.clear();
        h.time += 1.0;
        assert_eq!(h.click(TAB_1), [TabEvent::Select(h.ids()[1])]);
        h.mouse(pos2(450.0, 300.0));
        h.mouse(pos2(450.0, 300.0));
        assert!(h.below_touched && h.commands.is_empty());
    }
}

#[test]
fn caption_buttons() {
    for scale in SCALES {
        let mut h = Harness::new(scale, 1);
        for pos in [MINIMIZE, MAXIMIZE, CAPTION_CLOSE] {
            h.click(pos);
        }
        assert_eq!(h.commands, [Cmd::Minimized(true), Cmd::Maximized(true), Cmd::Close]);
        h.commands.clear();
        h.maximized = true;
        h.click(MAXIMIZE);
        assert_eq!(h.commands, [Cmd::Maximized(false)]);
    }
}

#[test]
fn resize_zones_win_over_what_is_below() {
    use egui::ResizeDirection as D;
    for scale in SCALES {
        let mut h = Harness::new(scale, 20);
        for (pos, direction) in [
            (pos2(120.0, 1.0), D::North),
            (pos2(898.0, 2.0), D::NorthEast),
            (pos2(2.0, 2.0), D::NorthWest),
            (pos2(1.0, 300.0), D::West),
            (pos2(899.0, 300.0), D::East),
            (pos2(450.0, 598.0), D::South),
            (pos2(897.0, 597.0), D::SouthEast),
            (pos2(3.0, 597.0), D::SouthWest),
        ] {
            let events = h.click(pos);
            assert_eq!((events, std::mem::take(&mut h.commands)), (Vec::new(), vec![Cmd::BeginResize(direction)]), "at {pos:?}, {scale}x");
        }
        h.mouse(pos2(1.0, 300.0));
        h.mouse(pos2(1.0, 300.0));
        assert!(!h.below_touched);
    }
}

#[test]
fn resize_zones_follow_the_window_size() {
    let mut h = Harness::new(1.0, 1);
    for size in [vec2(1600.0, 1000.0), SIZE] {
        h.size = size;
        h.frame(Vec::new());
        h.click(pos2(size.x - 1.0, size.y - 100.0));
        h.click(pos2(size.x - 200.0, size.y - 1.0));
        use egui::ResizeDirection as D;
        assert_eq!(std::mem::take(&mut h.commands), [Cmd::BeginResize(D::East), Cmd::BeginResize(D::South)]);
    }
}

#[test]
fn an_idle_bar_does_not_repaint() {
    let mut h = Harness::new(1.0, 20);
    // The app icon decodes on another thread, and repaints until it is there.
    for _ in 0..500 {
        h.frame(Vec::new());
        if h.repaint_delay == std::time::Duration::MAX {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("still repainting after 5 s");
}

#[test]
fn maximized_has_no_resize_zones_and_the_top_pixel_clicks_through() {
    let mut h = Harness::new(1.0, 3);
    h.maximized = true;
    h.frame(Vec::new());
    h.click(pos2(899.0, 0.0));
    assert_eq!(h.commands, [Cmd::Close]);
}

#[test]
fn shortcuts() {
    let mut h = Harness::new(1.0, 3);
    let active = h.tabs.active_id();
    let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
    for (key, modifiers, want) in [(Key::N, ctrl, TabEvent::New), (Key::W, ctrl, TabEvent::Close(active)), (Key::Tab, ctrl, TabEvent::Next), (Key::Tab, ctrl | Modifiers::SHIFT, TabEvent::Previous)] {
        assert_eq!(h.key(key, modifiers), [want]);
        h.frame(Vec::new());
    }
    assert!(h.ctx.memory(|m| m.focused()).is_none(), "Ctrl+Tab focused a widget");
    h.key(Key::F11, Modifiers::NONE);
    assert_eq!(h.commands, [Cmd::Fullscreen(true), Cmd::Decorations(false)]);
}
