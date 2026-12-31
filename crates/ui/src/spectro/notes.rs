//! The note scene of a spectrogram strip: hit-testing and painting; the geometry is in `glyphs`, the look in `paint`.

use std::cell::RefCell;
use std::collections::HashMap;

use egui::{Color32, Painter, Pos2, Rect};
use fretscribe_core::{Note, NoteTimes, Technique};

use super::glyphs::{items_in, layout, GlyphItem, NoteMetrics, Scene};
pub use super::glyphs::{HitZone, LinkKind};
use super::paint::{self, style, Built, Look};
use crate::view::{PitchView, TimelineView};

/// Notes in time and pitch, previewed while dragging or pasting. `link_to` and `legato_from` are
/// indices into `glyphs`.
#[derive(Clone, Debug, PartialEq)]
pub struct GhostShape {
    pub glyphs: Vec<GhostGlyph>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GhostGlyph {
    pub midi: u8,
    pub start_sec: f64,
    pub end_sec: f64,
    pub link_to: Option<(usize, LinkKind)>,
    pub legato_from: Option<usize>,
    pub grace: bool,
    pub technique: Option<Technique>,
    pub vibrato: bool,
}

impl GhostShape {
    pub fn note(midi: u8, start_sec: f64, end_sec: f64) -> Self {
        Self { glyphs: vec![GhostGlyph { midi, start_sec, end_sec, link_to: None, legato_from: None, grace: false, technique: None, vibrato: false }] }
    }

    fn items(&self) -> Vec<GlyphItem> {
        self.glyphs
            .iter()
            .enumerate()
            .map(|(i, g)| GlyphItem {
                id: i as u64,
                midi: g.midi,
                start_sec: g.start_sec,
                end_sec: g.end_sec,
                link: g.link_to.filter(|l| l.1 != LinkKind::PreBend).map(|(to, kind)| (to as u64, kind)),
                legato_from: g.legato_from.map(|from| from as u64),
                grace: g.grace,
                technique: g.technique,
                vibrato: g.vibrato,
                ghost: false,
                pre_bend: g.link_to.filter(|l| l.1 == LinkKind::PreBend).map(|l| l.0 as u64),
                stroke_main: None,
            })
            .collect()
    }
}

/// Screen mapping of one spectrogram strip; shared by drawing, hit-testing and the readout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpectroGeometry {
    pub rect: Rect,
    pub view: TimelineView,
    pub pitch: PitchView,
}

impl SpectroGeometry {
    pub fn sec_to_x(&self, sec: f64) -> f32 {
        self.rect.left() + self.view.sec_to_x(sec)
    }

    pub fn x_to_sec(&self, x: f32) -> f64 {
        self.view.x_to_sec(x - self.rect.left())
    }

    pub fn midi_to_y(&self, midi: f32) -> f32 {
        self.pitch.midi_to_y(midi, self.rect.top(), self.rect.height())
    }

    pub fn y_to_midi(&self, y: f32) -> f32 {
        self.pitch.y_to_midi(y, self.rect.top(), self.rect.height())
    }

    pub fn metrics(&self) -> NoteMetrics {
        NoteMetrics::new(self.rect.height() / self.pitch.span())
    }
}

/// Beyond the strip, in note heights plus pixels, within which off-screen notes are still laid out.
const CULL_MARGIN_NOTES: f32 = 12.0;
const CULL_MARGIN_PX: f32 = 40.0;

/// The layout of the notes that can show in a strip, built once per frame and shared by drawing and
/// hit-testing.
#[derive(Debug)]
pub struct NoteScene {
    items: Vec<GlyphItem>,
    scene: Scene,
    metrics: NoteMetrics,
    /// x of t = 0, where the stripes start.
    origin: f32,
    built: RefCell<Option<Built>>,
}

impl NoteScene {
    pub fn build(geo: &SpectroGeometry, notes: &[Note], times: &NoteTimes) -> Self {
        let metrics = geo.metrics();
        let margin = CULL_MARGIN_NOTES * metrics.height_px + CULL_MARGIN_PX;
        let window = (geo.x_to_sec(geo.rect.left() - margin), geo.x_to_sec(geo.rect.right() + margin));
        Self::of(geo, items_in(notes, times, Some(window)))
    }

    pub(crate) fn ghost(geo: &SpectroGeometry, ghost: &GhostShape) -> Self {
        Self::of(geo, ghost.items())
    }

    fn of(geo: &SpectroGeometry, items: Vec<GlyphItem>) -> Self {
        let metrics = geo.metrics();
        let scene = layout(geo, &items, &metrics);
        Self { items, scene, metrics, origin: geo.sec_to_x(0.0), built: RefCell::default() }
    }

    pub fn paint(&self, painter: &Painter, look: &Look) {
        paint::paint(painter, &self.scene, &self.items, &self.metrics, &mut self.built.borrow_mut(), look, self.origin);
    }

    /// Faint tails from each note's end to its let ring end.
    pub(crate) fn draw_tails(&self, painter: &Painter, geo: &SpectroGeometry, tails: &HashMap<u64, f64>) {
        for (id, &sec) in tails {
            let Some(r) = self.scene.rects.get(id).copied() else { continue };
            let end = geo.sec_to_x(sec);
            if end > r.right() {
                let tail = Rect::from_min_max(egui::pos2(r.right(), r.center().y - r.height() * 0.2), egui::pos2(end, r.center().y + r.height() * 0.2));
                painter.rect_filled(tail.intersect(painter.clip_rect()), 1.0, Color32::from_rgba_premultiplied(93, 93, 93, 28));
            }
        }
    }

    /// The note under `pos` and the zone hit.
    pub fn hit(&self, pos: Pos2) -> Option<(u64, HitZone)> {
        self.scene.hit(pos)
    }
}

pub fn hit_test(geo: &SpectroGeometry, notes: &[Note], times: &NoteTimes, pos: Pos2) -> Option<(u64, HitZone)> {
    NoteScene::build(geo, notes, times).hit(pos)
}

/// The notes of one strip, painted after the widget so that they lie above the grid and bar lines.
pub struct NoteLayer {
    /// Where to paint.
    pub clip: Rect,
    pub(crate) scene: std::rc::Rc<NoteScene>,
    pub(crate) ghost: Option<std::rc::Rc<NoteScene>>,
    pub(crate) look: Look,
    /// The pitch labels, which stay above the notes.
    pub(crate) labels: Vec<egui::Shape>,
}

impl NoteLayer {
    pub fn paint(self, painter: &Painter) {
        let painter = painter.with_clip_rect(self.clip);
        self.scene.paint(&painter, &self.look);
        if let Some(ghost) = &self.ghost {
            ghost.paint(&painter, &Look { opacity: style::COPY_OPACITY, ..Look::default() });
        }
        painter.extend(self.labels);
    }
}
