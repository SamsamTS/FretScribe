//! The note × link cases of `note-editor-notes-links.svg`, painted by the editor's painter.
//! `note_glyphs [--screenshot out.png]`.

mod shared;

use std::collections::HashSet;

use eframe::egui::{self, pos2, vec2, Color32, FontId, Rect};
use fretscribe_core::{generate_measures, GraceKind, GraceNote, Legato, LegatoLink, Note, NoteTimes, Technique, TempoMap, TimeSignature};
use fretscribe_ui::spectro::{Look, NoteScene, SpectroGeometry};
use fretscribe_ui::theme;
use fretscribe_ui::view::{PitchView, TimelineView};

const ROW: f32 = 22.0;
const CELL: egui::Vec2 = vec2(258.0, 126.0);
const COLUMNS: usize = 5;

/// A note: id, row from the top (0 to 3), x and width in pixels.
type Spec = (u64, u8, f32, f32);
type Cell = (&'static str, &'static [Spec], fn(&mut [Note]));

fn link(n: &mut [Note], i: usize, to: u64, t: Technique) {
    (n[i].link_to, n[i].technique) = (Some(to), Some(t));
}

fn legato(n: &mut [Note], to: usize, from: u64) {
    n[to].legato = Some(LegatoLink { kind: Legato::HammerOn, from });
}

fn grace(n: &mut [Note], i: usize, main: u64, kind: GraceKind) {
    n[i].grace_of = Some(GraceNote { main, kind, on_beat: matches!(kind, GraceKind::StrokeDown | GraceKind::StrokeUp) });
}

fn technique(n: &mut [Note], t: Technique) {
    n[0].technique = Some(t);
}

const ONE: &[Spec] = &[(1, 1, 14.0, 100.0)];
const PAIR: &[Spec] = &[(1, 2, 14.0, 22.0), (2, 0, 100.0, 70.0)];
const NEXT: &[Spec] = &[(1, 2, 14.0, 70.0), (2, 1, 84.0, 80.0)];
const GRACE: &[Spec] = &[(1, 2, 14.0, 12.0), (2, 1, 26.0, 90.0)];
const STROKE: &[Spec] = &[(1, 0, 24.0, 40.0), (2, 1, 30.0, 40.0), (3, 2, 74.0, 90.0)];
const CHAIN: &[Spec] = &[(1, 2, 10.0, 22.0), (2, 1, 60.0, 22.0), (3, 0, 110.0, 70.0)];

const CELLS: &[Cell] = &[
    ("Normal", ONE, |_| {}),
    ("Selected", ONE, |_| {}),
    ("Hovered", ONE, |_| {}),
    ("Repeat copy", ONE, |_| {}),
    ("Ghost", ONE, |n| n[0].ghost = true),
    ("Dead", ONE, |n| technique(n, Technique::Dead)),
    ("Palm mute", ONE, |n| technique(n, Technique::PalmMute)),
    ("Natural harmonic", ONE, |n| technique(n, Technique::Harmonic)),
    ("Pinch harmonic", ONE, |n| technique(n, Technique::PinchHarmonic)),
    ("Slap", ONE, |n| technique(n, Technique::Slap)),
    ("Vibrato", ONE, |n| n[0].vibrato = true),
    ("Ghost + vibrato", ONE, |n| (n[0].ghost, n[0].vibrato) = (true, true)),
    ("Acciaccatura", GRACE, |n| grace(n, 0, 2, GraceKind::Acciaccatura)),
    ("Grace legato", GRACE, |n| {
        grace(n, 0, 2, GraceKind::Acciaccatura);
        legato(n, 1, 1);
    }),
    ("Brush stroke", STROKE, |n| {
        grace(n, 0, 3, GraceKind::StrokeDown);
        grace(n, 1, 3, GraceKind::StrokeDown);
    }),
    ("Pre-bend", &[(1, 2, 14.0, 14.0), (2, 1, 28.0, 100.0)], |n| grace(n, 0, 2, GraceKind::PreBend)),
    ("Slide", PAIR, |n| link(n, 0, 2, Technique::Slide)),
    ("Shift slide", PAIR, |n| link(n, 0, 2, Technique::ShiftSlide)),
    ("Bend up", PAIR, |n| link(n, 0, 2, Technique::Bend)),
    ("Bend release", &[(1, 0, 14.0, 22.0), (2, 2, 100.0, 70.0)], |n| link(n, 0, 2, Technique::Bend)),
    ("Hammer-on", NEXT, |n| legato(n, 1, 1)),
    ("Pull-off", &[(1, 1, 14.0, 70.0), (2, 2, 84.0, 80.0)], |n| legato(n, 1, 1)),
    ("Tie", &[(1, 1, 14.0, 70.0), (2, 1, 84.0, 80.0)], |n| legato(n, 1, 1)),
    ("Ghost hammer-on", NEXT, |n| {
        legato(n, 1, 1);
        n[1].ghost = true;
    }),
    ("Slide chain", CHAIN, |n| {
        link(n, 0, 2, Technique::Slide);
        link(n, 1, 3, Technique::Slide);
    }),
    ("Slide then bend", CHAIN, |n| {
        link(n, 0, 2, Technique::Slide);
        link(n, 1, 3, Technique::Bend);
    }),
    ("Slide in", &[(1, 2, 14.0, 16.0), (2, 1, 70.0, 90.0)], |n| {
        technique(n, Technique::Dead);
        n[0].link_to = Some(2);
    }),
    ("Widths 1 3 8 24", &[(1, 1, 14.0, 1.0), (2, 1, 24.0, 3.0), (3, 1, 34.0, 8.0), (4, 1, 50.0, 24.0)], |_| {}),
    ("Height 10", NEXT, |n| legato(n, 1, 1)),
    ("Height 4", NEXT, |n| legato(n, 1, 1)),
];

fn paint(ui: &mut egui::Ui) {
    let mut next = 1;
    let map = TempoMap::new(&generate_measures(0.0, 20.0, 120.0, TimeSignature::COMMON, &mut next));
    for (i, (name, specs, setup)) in CELLS.iter().enumerate() {
        let at = ui.min_rect().min + vec2((i % COLUMNS) as f32 * CELL.x, (i / COLUMNS) as f32 * CELL.y);
        let cell = Rect::from_min_size(at, CELL - vec2(8.0, 8.0));
        let painter = ui.painter_at(cell);
        painter.rect_filled(cell, 6.0, Color32::from_rgb(0x1b, 0x1e, 0x24));
        let row = match *name {
            "Height 10" => 10.0,
            "Height 4" => 4.0,
            _ => ROW,
        };
        let mut notes: Vec<Note> = specs.iter().map(|&(id, r, x, w)| Note::new(id, 67 - r, map.sec_to_pos(f64::from(x) / 100.0), map.sec_to_pos(f64::from(x + w) / 100.0))).collect();
        setup(&mut notes);
        let times = NoteTimes::build(&notes, &map);
        let geo = SpectroGeometry {
            rect: Rect::from_min_size(cell.min + vec2(0.0, 6.0), vec2(cell.width(), 4.0 * row)),
            view: TimelineView::new(0.0, 100.0),
            pitch: PitchView { min_midi: 63.5, max_midi: 67.5 },
        };
        let mut look = Look::default();
        match *name {
            "Selected" => look.selected = HashSet::from([1]),
            "Hovered" => look.hovered = HashSet::from([1]),
            "Repeat copy" => look.dimmed = HashSet::from([1]),
            _ => {}
        }
        NoteScene::build(&geo, &notes, &times).paint(&painter, &look);
        painter.text(pos2(cell.left() + 8.0, cell.bottom() - 6.0), egui::Align2::LEFT_BOTTOM, name, FontId::proportional(11.0), theme::HINT);
    }
}

struct Demo {
    shot: Option<std::path::PathBuf>,
    frames: u32,
}

impl eframe::App for Demo {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        egui::CentralPanel::default().show(ui, paint);
        if let Some(path) = &self.shot {
            shared::screenshot_then_close(&ctx, path, &mut self.frames, 5);
        }
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    let shot = args.iter().position(|a| a == "--screenshot").and_then(|i| args.get(i + 1)).map(Into::into);
    let size = vec2(COLUMNS as f32 * CELL.x + 16.0, CELLS.len().div_ceil(COLUMNS) as f32 * CELL.y + 16.0);
    eframe::run_native(
        "FretScribe notes",
        eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size(size), ..Default::default() },
        Box::new(move |cc| {
            theme::install_fonts(&cc.egui_ctx);
            theme::apply(&cc.egui_ctx);
            Ok(Box::new(Demo { shot, frames: 0 }))
        }),
    )
}
