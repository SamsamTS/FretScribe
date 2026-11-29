//! A try-out of the title bar with tabs on a window without system decorations. U toggles unsaved.
//! `wintab_demo [--tabs N] [--screenshot out.png]`.

mod shared;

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
}

impl eframe::App for Demo {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        let items: Vec<TabItem> = self.tabs.iter().map(|(id, t)| TabItem { id, title: &t.title, tooltip: &t.title, unsaved: t.unsaved }).collect();
        for event in title_bar::show(ui, "FretScribe", &items, self.tabs.active_id()) {
            self.handle(ctx, event);
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::U)) {
            let tab = self.tabs.active_mut();
            tab.unsaved = !tab.unsaved;
        }
        egui::CentralPanel::default().show(ui, |_| {});
        if let Some(path) = &self.shot {
            shared::screenshot_then_close(ctx, path, &mut self.frames, 20);
        }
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
