//! Live feedback painted over the source lane: marquee and the labels of a note being drawn.

use egui::{pos2, vec2, Color32, FontId, Painter, Pos2, Rect, Stroke, StrokeKind};

use fretscribe_core::LinkType;

use super::NoteEditor;
use crate::spectro::SpectroGeometry;

const WARNING: Color32 = Color32::from_rgb(255, 190, 70);

fn label(painter: &Painter, at: Pos2, text: &str, color: Color32) {
    let galley = painter.layout_no_wrap(text.to_owned(), FontId::monospace(11.0), color);
    let rect = Rect::from_min_size(at, galley.size()).expand2(vec2(4.0, 2.0));
    painter.rect_filled(rect, 3.0, Color32::from_black_alpha(210));
    painter.galley(at, galley, color);
}

pub fn paint(painter: &Painter, geo: &SpectroGeometry, editor: &NoteEditor) {
    if let Some((a, b)) = editor.marquee {
        let rect = Rect::from_two_pos(a, b);
        painter.rect_filled(rect, 0.0, Color32::from_rgba_premultiplied(75, 75, 75, 18));
        painter.rect_stroke(rect, 0.0, Stroke::new(1.0_f32, Color32::from_rgba_premultiplied(213, 213, 213, 170)), StrokeKind::Inside);
    }
    if let Some(feedback) = &editor.feedback {
        for (sec, midi, text) in &feedback.labels {
            let at = pos2(geo.sec_to_x(*sec), geo.midi_to_y(f32::from(*midi)) - 20.0);
            label(painter, at, text, Color32::WHITE);
        }
    }
}

impl NoteEditor {
    /// The interval and the warning of the note being drawn, shown under the hover readout.
    pub fn draw_info(&self) -> Vec<(String, Color32)> {
        let Some(feedback) = &self.feedback else { return Vec::new() };
        let interval = feedback.interval.as_ref().map(|interval| {
            let kind = feedback.link.map_or("", |k| match k {
                LinkType::Slide => "Slide ",
                LinkType::ShiftSlide => "Shift slide ",
                LinkType::Bend => "Bend ",
                LinkType::Legato => "Legato ",
                LinkType::Tied => "Tie ",
                LinkType::Dashed => "",
            });
            (format!("{kind}{interval}"), Color32::WHITE)
        });
        interval.into_iter().chain(feedback.warning.clone().map(|w| (w, WARNING))).collect()
    }
}
