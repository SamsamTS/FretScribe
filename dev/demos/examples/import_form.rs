//! The import form over an empty editor. `import_form <file> [--append] [--screenshot out.png]`.

mod shared;

use eframe::egui;
use fretscribe_app::import_form::{show, ImportPanel};
use fretscribe_app::luts::LutSet;
use fretscribe_app::session::Session;
use fretscribe_app::store::AudioStore;
use fretscribe_core::{Project, ProjectFile, TimeSignature, Track, TrackRole};
use fretscribe_ui::theme;

struct Preview {
    session: Session,
    shot: Option<std::path::PathBuf>,
    frames: u32,
}

impl eframe::App for Preview {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        egui::CentralPanel::default().show(ui, |_| {});
        show(ctx, &mut self.session);
        if let Some(path) = &self.shot {
            shared::screenshot_then_close(ctx, path, &mut self.frames, 8);
        }
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    let project = Project::new(Track::new(1, "Blackbird", TrackRole::Guitar), 20.0, 120.0, TimeSignature::COMMON);
    let mut session = Session::new(ProjectFile::new(project), Default::default(), None, AudioStore::default(), &Default::default(), LutSet::scan(None));
    let path = args.get(1).expect("a notation file");
    let mut panel = ImportPanel::new(path.rsplit('/').next().unwrap().into(), path.rsplit('.').next().unwrap(), std::fs::read(path).unwrap()).unwrap();
    if args.iter().any(|a| a == "--append") {
        panel.merge = fretscribe_import::Merge::Append;
    }
    session.import = Some(panel);
    let shot = args.iter().position(|a| a == "--screenshot").and_then(|i| args.get(i + 1)).map(Into::into);
    eframe::run_native(
        "FretScribe import form",
        eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size([700.0, 760.0]), ..Default::default() },
        Box::new(|cc| {
            theme::install_fonts(&cc.egui_ctx);
            theme::apply(&cc.egui_ctx);
            fretscribe_ui::kit::install(&cc.egui_ctx);
            Ok(Box::new(Preview { session, shot, frames: 0 }))
        }),
    )
}
