//! A try-out of the title bar with tabs on a window without system decorations. U toggles unsaved.
//! `wintab_demo [--tabs N] [--screenshot out.png]`.

use eframe::egui::{self, Key, ViewportCommand};
use fretscribe_ui::tabs::{Close, TabId, TabList};
use fretscribe_ui::title_bar::{self, TabEvent, TabItem};
use fretscribe_ui::{kit, theme};

struct Tab {
    title: String,
    unsaved: bool,
}

struct Demo {
    tabs: TabList<Tab>,
    created: u32,
    shot: Option<std::path::PathBuf>,
    frames: u32,
}

impl Demo {
    fn new_tab(&mut self) -> Tab {
        self.created += 1;
        Tab { title: format!("Tab {}", self.created), unsaved: false }
    }

    fn handle(&mut self, ctx: &egui::Context, event: TabEvent) {
        let closing: Vec<TabId> = match event {
            TabEvent::Select(id) => return self.tabs.select(id),
            TabEvent::Next | TabEvent::Previous => return self.tabs.cycle(event == TabEvent::Next),
            TabEvent::New => {
                let tab = self.new_tab();
                self.tabs.add(tab);
                return;
            }
            TabEvent::Move(id, to) => return self.tabs.move_to(id, to),
            TabEvent::Close(id) => vec![id],
            TabEvent::CloseOthers(id) => self.tabs.others(id),
            TabEvent::CloseRight(id) => self.tabs.right_of(id),
        };
        for id in closing {
            if matches!(self.tabs.close(id), Close::Last) {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    fn screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = &self.shot else { return };
        self.frames += 1;
        if self.frames == 20 {
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(egui::UserData::default()));
        }
        ctx.request_repaint();
        let image = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None }));
        if let Some(img) = image {
            let rgba: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            if let Err(e) = image::save_buffer(path, &rgba, img.width() as u32, img.height() as u32, image::ColorType::Rgba8) {
                eprintln!("{e}");
            }
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
}

impl eframe::App for Demo {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let items: Vec<TabItem> = self.tabs.iter().map(|(id, t)| TabItem { id, title: &t.title, tooltip: &t.title, unsaved: t.unsaved }).collect();
        for event in title_bar::show(ctx, "FretScribe", &items, self.tabs.active_id()) {
            self.handle(ctx, event);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::U)) {
            let tab = self.tabs.active_mut();
            tab.unsaved = !tab.unsaved;
        }
        egui::CentralPanel::default().show(ctx, |_| {});
        self.screenshot(ctx);
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    let arg = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1));
    let mut demo = Demo { tabs: TabList::new(Tab { title: "Tab 1".into(), unsaved: false }), created: 1, shot: arg("--screenshot").map(Into::into), frames: 0 };
    for _ in 1..arg("--tabs").and_then(|n| n.parse().ok()).unwrap_or(1) {
        let tab = demo.new_tab();
        demo.tabs.add(tab);
    }
    let mut viewport = title_bar::decorate(egui::ViewportBuilder::default().with_inner_size([900.0, 600.0]).with_min_inner_size([900.0, 600.0]).with_title("FretScribe"));
    match eframe::icon_data::from_png_bytes(theme::ICON_PNG) {
        Ok(icon) => viewport = viewport.with_icon(icon),
        Err(e) => eprintln!("{e}"),
    }
    eframe::run_native(
        "wintab_demo",
        eframe::NativeOptions { viewport, centered: true, ..Default::default() },
        Box::new(|cc| {
            theme::install_fonts(&cc.egui_ctx);
            kit::install(&cc.egui_ctx);
            theme::apply(&cc.egui_ctx);
            Ok(Box::new(demo))
        }),
    )
}
