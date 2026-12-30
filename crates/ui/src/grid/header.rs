//! The per-measure header band at the top of the timeline. Items that do not fit the visible part of a measure
//! are dropped by priority; the others stick to the left edge of the view while the measure starts before it.

use egui::{pos2, vec2, Align2, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Id, Image, Key, Modifiers, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo};
use fretscribe_core::{contiguous_same, valid_tempo, Measure, NotePolicy, TimeSignature};

use super::{format_bpm, format_time, GridEvent, GridOverlay};
use crate::kit::Tip as _;
use crate::view::{RegionSelection, MEASURE_HEADER_H};
use crate::{kit, theme};
use fretscribe_core::repeat::{self, pass_label, Section};

pub(super) const CONTROL: f32 = 26.0;
pub(super) const GAP: f32 = 4.0;
const PAD: f32 = 8.0;
const TEXT_PAD: f32 = 8.0;
/// The tempo's quarter note (Bravura's metronome mark): its size, its drop so that the head sits on the
/// digits' baseline, and the room it takes before the "= 56".
const NOTE_SIZE: f32 = 18.0;
const NOTE_DROP: f32 = 3.0;
const NOTE_W: f32 = 16.0;
const TEMPO_NOTE: &str = "\u{ECA5}";
const POPUP_W: f32 = 208.0;
const APPLY: f32 = 32.0;
const REGION_EPS: f64 = 1e-3;
/// An effective tempo closer than this to the defined one is not shown.
const FITTED_MIN_DIFF_BPM: f64 = 0.5;

/// What the header needs besides the grid.
#[derive(Clone, Copy)]
pub struct HeaderData {
    pub region: Option<RegionSelection>,
    pub audio_len_sec: f64,
    /// Leading measures that are only padding: no header, and the next one is number 1.
    pub ignored: usize,
}

/// In display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    /// A copy shows `↻ n` instead.
    Number,
    RepeatStart,
    TimeSig,
    Tempo,
    LetRing,
    Endings,
    RepeatEnd,
    Lock,
    Overflow,
}

impl Item {
    pub const ALL: [Self; 9] = [Self::Number, Self::RepeatStart, Self::TimeSig, Self::Tempo, Self::LetRing, Self::Endings, Self::RepeatEnd, Self::Lock, Self::Overflow];
    const PRIORITY: [Self; 9] = [Self::Number, Self::Endings, Self::Overflow, Self::Lock, Self::TimeSig, Self::Tempo, Self::LetRing, Self::RepeatStart, Self::RepeatEnd];

    pub fn enabled(self, locked: bool) -> bool {
        !(locked && matches!(self, Self::TimeSig | Self::Tempo))
    }
}

/// The items (indexed like `Item::ALL`) that fit in `avail` px: a strict prefix of the priority order,
/// skipping those the measure does not have (width 0).
pub fn visible_items(avail: f32, widths: &[f32; 9]) -> [bool; 9] {
    let mut shown = [false; 9];
    let mut used = 2.0 * PAD - GAP;
    for item in Item::PRIORITY.into_iter().filter(|&i| widths[i as usize] > 0.0) {
        used += widths[item as usize] + GAP;
        if used > avail {
            break;
        }
        shown[item as usize] = true;
    }
    shown
}

pub fn confidence_color(confidence: f32) -> Color32 {
    match confidence {
        c if c >= 0.8 => theme::CONFIDENCE_HIGH,
        c if c >= 0.5 => theme::CONFIDENCE_MID,
        _ => theme::CONFIDENCE_LOW,
    }
}

/// The tempo the barlines really give, shown beside the defined one when they differ.
pub fn fitted_suffix(tempo_bpm: f64, effective_bpm: f64) -> Option<String> {
    ((effective_bpm - tempo_bpm).abs() >= FITTED_MIN_DIFF_BPM).then(|| format!("({})", format_bpm(effective_bpm)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Tempo,
    TimeSig,
}

impl Field {
    fn title(self) -> &'static str {
        match self {
            Self::Tempo => "Tempo (BPM)",
            Self::TimeSig => "Time signature",
        }
    }

    pub fn text(self, m: &Measure) -> String {
        match self {
            Self::Tempo => format_bpm(m.tempo_bpm),
            Self::TimeSig => format!("{}/{}", m.time_sig.numerator, m.time_sig.denominator),
        }
    }

    /// How many following measures "apply to following" would also change.
    pub fn following(self, measures: &[Measure], index: usize) -> usize {
        let run = match self {
            Self::Tempo => contiguous_same(measures, index, |m| (m.tempo_bpm.to_bits(), m.locked)),
            Self::TimeSig => contiguous_same(measures, index, |m| (m.time_sig, m.locked)),
        };
        run.len().saturating_sub(1)
    }

    /// The event applying `text`, if it is valid.
    pub fn event(self, text: &str, index: usize, propagate: bool, policy: NotePolicy) -> Option<GridEvent> {
        let text = text.trim();
        match self {
            Self::Tempo => {
                let bpm = text.parse().ok().filter(|&b| valid_tempo(b))?;
                Some(GridEvent::TempoApplied { index, bpm, propagate, policy })
            }
            Self::TimeSig => {
                let (n, d) = text.split_once('/')?;
                let sig = TimeSignature::new(n.trim().parse().ok()?, d.trim().parse().ok()?);
                sig.is_valid().then_some(GridEvent::TimeSigApplied { index, sig, propagate, policy })
            }
        }
    }
}

/// Outside "Edit measures": the measure's facts and let ring; the lock shows only where there is one.
fn item_in_readonly(item: Item, m: &Measure, b: &RepeatButtons) -> bool {
    match item {
        Item::Number | Item::TimeSig | Item::Tempo | Item::LetRing => true,
        Item::Lock => m.locked,
        Item::RepeatStart => b.start == Some(true),
        Item::RepeatEnd => b.end.flatten().is_some(),
        Item::Endings => b.ending.as_ref().is_some_and(|label| !label.is_empty()),
        Item::Overflow => false,
    }
}

/// A click on one of the three toggles; Ctrl also applies it to the following measures.
pub fn toggle_event(item: Item, index: usize, m: &Measure, propagate: bool) -> Option<GridEvent> {
    match item {
        Item::LetRing => Some(GridEvent::LetRingToggled { index, on: !m.let_ring, propagate }),
        Item::Lock => Some(GridEvent::LockToggled { index, on: !m.locked, propagate }),
        _ => None,
    }
}

pub fn number_event(index: usize, shift: bool, double: bool) -> GridEvent {
    if double {
        GridEvent::MeasureLoopRequested(index)
    } else {
        GridEvent::MeasureSelected { index, extend: shift }
    }
}

/// The repeat controls of one measure.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RepeatButtons {
    /// `||:`, lit when a repeat starts here.
    pub start: Option<bool>,
    /// `:||`, with the passes when a repeat ends here.
    pub end: Option<Option<u8>>,
    /// The alternate-endings button, with the passes when the measure does not play on all of them.
    pub ending: Option<String>,
    /// The index of the measure a copy repeats.
    pub copy_of: Option<usize>,
}

/// `passes` is `repeat::passes(measures)`.
pub fn repeat_buttons(measures: &[Measure], sections: &[Section], passes: &[Vec<u8>], index: usize) -> RepeatButtons {
    let m = &measures[index];
    let copy_of = m.repeat_of.map(|_| repeat::source(measures, index));
    let mut b = RepeatButtons { copy_of, ..RepeatButtons::default() };
    match sections.iter().find(|s| s.contains(index)) {
        Some(s) => {
            let some = passes[index].len() < usize::from(s.plays);
            b.ending = Some(if some { pass_label(&passes[index]) } else { String::new() });
            b.start = m.repeat_start.then_some(true);
            b.end = m.repeat_end.map(Some);
        }
        None => match repeat::open_start(measures) {
            Some(open) => {
                b.start = (open == index).then_some(true);
                b.end = (open <= index && !sections.iter().any(|s| (open..=index).contains(&s.start))).then_some(None);
            }
            None => b.start = Some(false),
        },
    }
    if copy_of.is_some() {
        (b.start, b.end) = (None, None);
    }
    b
}

/// A header control painted at `rect`; a disabled one only shows its tooltip.
pub(super) fn chip(ui: &mut Ui, rect: Rect, id: Id, enabled: bool, on: bool, tip: &str) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let mut r = ui.interact(rect, id, sense);
    r.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, tip));
    let (mut fill, mut edge) = match (on, enabled && r.hovered()) {
        (true, _) => (theme::accent().gamma_multiply(0.16), theme::accent()),
        (_, true) => (theme::PANEL_BG, theme::BORDER_STRONG),
        _ => (theme::INPUT_BG, theme::BORDER),
    };
    if !enabled {
        (fill, edge) = (fill.gamma_multiply(0.4), edge.gamma_multiply(0.4));
        r = r.on_hover_cursor(CursorIcon::NotAllowed);
    }
    ui.painter().rect(rect, CornerRadius::same(kit::SMALL_R), fill, Stroke::new(1.0_f32, edge), StrokeKind::Inside);
    r.tip(tip)
}

pub(super) fn paint_icon(ui: &Ui, name: &str, center: egui::Pos2, side: f32, enabled: bool) {
    let tint = if enabled { Color32::WHITE } else { Color32::WHITE.gamma_multiply(0.4) };
    Image::new(kit::icon(name)).tint(tint).paint_at(ui, Rect::from_center_size(center, vec2(side, side)));
}

pub(super) fn width_of(ui: &Ui, text: &str, font: FontId) -> f32 {
    ui.painter().layout_no_wrap(text.to_owned(), font, theme::TEXT).size().x
}

/// One measure's header: its texts and the widths of all items.
struct Content {
    index: usize,
    number: String,
    repeat: RepeatButtons,
    sig: String,
    tempo: String,
    fitted: Option<String>,
    /// The tempo the barlines give.
    effective: f64,
    widths: [f32; 9],
}

impl Content {
    fn new(ui: &Ui, index: usize, number: usize, m: &Measure, effective: f64, repeat: RepeatButtons) -> Self {
        let copy = repeat.copy_of.is_some();
        let number = if copy { format!("\u{21bb} {number}") } else { number.to_string() };
        let sig = Field::TimeSig.text(m);
        let tempo = format!("= {}", Field::Tempo.text(m));
        let fitted = fitted_suffix(m.tempo_bpm, effective);
        let text = |t: &str| width_of(ui, t, kit::medium13()) + 2.0 * TEXT_PAD;
        let extra = fitted.as_ref().map_or(0.0, |f| width_of(ui, f, kit::font13()) + GAP);
        // The number keeps a wider gap after it.
        let labelled = |label: &str| if label.is_empty() { CONTROL } else { CONTROL + width_of(ui, label, kit::medium13()) + GAP };
        let start = repeat.start.map_or(0.0, |_| CONTROL);
        let end = repeat.end.map_or(0.0, |plays| labelled(&plays.map_or_else(String::new, |n| format!("\u{d7}{n}"))));
        let ending = repeat.ending.as_deref().map_or(0.0, labelled);
        let own = |w: f32| if copy { 0.0 } else { w };
        let widths = [text(&number).max(CONTROL) + GAP, start, own(text(&sig).max(CONTROL)), own(text(&tempo) + NOTE_W + extra), own(CONTROL), ending, end, own(CONTROL), own(CONTROL)];
        Self { index, number, repeat, sig, tempo, fitted, effective, widths }
    }
}

impl GridOverlay<'_> {
    pub(super) fn header(&self, ui: &mut Ui, id: Id, rect: Rect, data: HeaderData, events: &mut Vec<GridEvent>) {
        let band = Rect::from_min_max(rect.left_top(), pos2(rect.right(), rect.top() + MEASURE_HEADER_H));
        let measures = self.tempo.measures();
        let painter = ui.painter_at(rect);
        painter.rect_filled(band, 0.0, theme::HEADER_BG);
        if self.editable {
            painter.rect_filled(band, 0.0, theme::accent().gamma_multiply(0.16));
        }
        let pointer = ui.input(|i| i.pointer.hover_pos());
        let mut visible = Vec::new();
        for (index, m) in measures.iter().enumerate().skip(data.ignored) {
            let end = self.tempo.grid_end_sec(index);
            let (x0, x1) = (self.x_of(rect, m.start_sec).max(rect.left()), self.x_of(rect, end).min(rect.right()));
            if x1 <= x0 {
                continue;
            }
            let area = Rect::from_x_y_ranges(x0..=x1, band.y_range());
            let end_in_audio = end.min(data.audio_len_sec);
            let selected = data.region.is_some_and(|r| r.start_sec <= m.start_sec.max(0.0) + REGION_EPS && r.end_sec >= end_in_audio - REGION_EPS);
            if selected {
                painter.rect_filled(area, 0.0, theme::HEADER_SELECTED);
                painter.hline(area.x_range(), area.bottom() - 1.0, Stroke::new(2.0_f32, theme::accent()));
                let below = Rect::from_min_max(pos2(x0, band.bottom()), pos2(x1, rect.bottom()));
                painter.rect_filled(below, 0.0, theme::accent().gamma_multiply(0.07));
            } else if pointer.is_some_and(|p| area.contains(p)) {
                painter.rect_filled(area, 0.0, theme::HEADER_HOVER);
            }
            visible.push((index, area));
        }
        painter.hline(band.x_range(), band.bottom(), Stroke::new(1.0_f32, theme::BORDER));
        Self::paint_measure_lines(&painter, self.tempo, self.view, band);
        let clip = ui.clip_rect();
        ui.set_clip_rect(clip.intersect(band));
        let (sections, passes) = (repeat::sections(measures), repeat::passes(measures));
        for (index, area) in visible {
            let buttons = repeat_buttons(measures, &sections, &passes, index);
            self.header_items(ui, id.with(("header", measures[index].id)), area, (index, data.ignored), buttons, events);
        }
        ui.set_clip_rect(clip);
    }

    fn header_items(&self, ui: &mut Ui, id: Id, area: Rect, (index, ignored): (usize, usize), buttons: RepeatButtons, events: &mut Vec<GridEvent>) {
        let measures = self.tempo.measures();
        let m = &measures[index];
        let number = repeat::display_number(measures, ignored, index);
        let content = Content::new(ui, index, number, m, self.tempo.effective_bpm(index), buttons);
        let mut shown = visible_items(area.width(), &content.widths);
        // A copy always says what it is.
        shown[Item::Number as usize] |= content.repeat.copy_of.is_some();
        let (mut left, mut right) = (area.left() + PAD, area.right() - PAD);
        // These hug the right edge, so they are placed from it.
        const RIGHT: [Item; 4] = [Item::Overflow, Item::Lock, Item::RepeatEnd, Item::Endings];
        let order = Item::ALL.iter().filter(|i| !RIGHT.contains(i)).chain(&RIGHT);
        for &item in order.filter(|&&i| shown[i as usize] && (self.editable || item_in_readonly(i, m, &content.repeat))) {
            let mut width = content.widths[item as usize];
            let x = if RIGHT.contains(&item) {
                right -= width + GAP;
                right + GAP
            } else {
                left += width + GAP;
                left - width - GAP
            };
            if item == Item::Number {
                width -= GAP;
            }
            let r = Rect::from_min_size(pos2(x, area.center().y - CONTROL / 2.0), vec2(width, CONTROL));
            self.header_item(ui, id.with(item as u8), r, item, &content, events);
        }
    }

    fn header_item(&self, ui: &mut Ui, id: Id, rect: Rect, item: Item, c: &Content, events: &mut Vec<GridEvent>) {
        let index = c.index;
        let m = &self.tempo.measures()[index];
        let enabled = item.enabled(m.locked) && (self.editable || item == Item::LetRing);
        let mods = ui.input(|i| i.modifiers);
        let text_color = if enabled { theme::TEXT } else { theme::TEXT.gamma_multiply(0.4) };
        match item {
            Item::Number => {
                let r = ui.interact(rect, id, Sense::click());
                if r.hovered() {
                    ui.painter().rect_filled(rect, CornerRadius::same(kit::SMALL_R), theme::BORDER);
                }
                let color = if c.repeat.copy_of.is_some() { theme::HINT } else { theme::TEXT };
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, &c.number, kit::medium13(), color);
                if let Some(source) = c.repeat.copy_of {
                    if r.clicked() {
                        events.push(GridEvent::MeasureRevealRequested(source));
                    }
                    let n = c.number.trim_start_matches(['\u{21bb}', ' ']);
                    r.tip(format!("Played copy of measure {n} (not numbered). Edits go to measure {n}. Click to jump there."));
                    return;
                }
                if r.clicked() {
                    events.push(number_event(index, mods.shift, r.double_clicked()));
                }
                let start = format_time(m.start_sec);
                r.tip(format!("Starts at {}\nClick: select, Shift+click: extend, double-click: loop", &start[..start.len().saturating_sub(2)]));
            }
            Item::TimeSig | Item::Tempo => {
                let field = if item == Item::Tempo { Field::Tempo } else { Field::TimeSig };
                let tip = match field {
                    Field::Tempo if m.locked => "Locked (acts as anchored)",
                    Field::TimeSig if m.locked => "Locked",
                    Field::Tempo if m.anchored => "Tempo (anchored: the start stays whatever happens before it)",
                    _ => field.title(),
                };
                let tip = if self.editable { tip.to_owned() } else { format!("{tip}. Change it in \"Edit measures\"") };
                // Read-only values are information: not dimmed like a locked measure's.
                let r = if self.editable { chip(ui, rect, id, enabled, false, &tip) } else { ui.interact(rect, id, Sense::hover()).tip(tip) };
                let text_color = if self.editable { text_color } else { theme::TEXT };
                let y = rect.center().y;
                if field == Field::TimeSig {
                    ui.painter().text(rect.center(), Align2::CENTER_CENTER, &c.sig, kit::medium13(), text_color);
                } else {
                    let left = rect.left() + TEXT_PAD;
                    let bravura = FontId::new(NOTE_SIZE, FontFamily::Name(crate::staff_view::FONT_NAME.into()));
                    ui.painter().text(pos2(left, y + NOTE_DROP), Align2::LEFT_CENTER, TEMPO_NOTE, bravura, text_color);
                    let main = ui.painter().text(pos2(left + NOTE_W, y), Align2::LEFT_CENTER, &c.tempo, kit::medium13(), text_color);
                    if let Some(fitted) = &c.fitted {
                        ui.painter().text(pos2(main.right() + GAP, y), Align2::LEFT_CENTER, fitted, kit::font13(), theme::HINT);
                    }
                }
                if self.editable {
                    self.field_popup(ui, &r, field, c, events);
                }
            }
            Item::LetRing | Item::Lock => {
                let (icon, on, tip) = match item {
                    Item::LetRing => ("let-ring", m.let_ring, "Let ring (I). Ctrl+click: also the following measures".to_owned()),
                    _ => ("lock", m.locked, "Lock: freezes tempo, signature and barlines. Ctrl+click: also the following measures".to_owned()),
                };
                let r = chip(ui, rect, id, enabled, on, &tip);
                paint_icon(ui, icon, rect.center(), 16.0, enabled);
                if r.clicked() {
                    events.extend(toggle_event(item, index, m, mods.command));
                }
            }
            Item::RepeatStart | Item::RepeatEnd | Item::Endings => self.repeat_item(ui, id, rect, item, &c.repeat, index, events),
            Item::Overflow => {
                let r = chip(ui, rect, id, true, false, "More");
                paint_icon(ui, "more", rect.center(), 16.0, true);
                let popup = id.with("menu");
                if r.clicked() {
                    kit::toggle(ui.ctx(), popup);
                }
                kit::menu(ui, popup, &r, true, 0.0, |ui| {
                    if self.structure_menu(ui, index, events) {
                        kit::close_all(ui.ctx());
                    }
                });
            }
        }
    }

    fn field_popup(&self, ui: &mut Ui, button: &Response, field: Field, c: &Content, events: &mut Vec<GridEvent>) {
        let (index, popup) = (c.index, button.id.with("popup"));
        let measures = self.tempo.measures();
        let opened = button.clicked();
        if opened {
            kit::toggle(ui.ctx(), popup);
            ui.data_mut(|d| {
                d.insert_temp(popup, field.text(&measures[index]));
                d.insert_temp(popup.with("focus"), true);
            });
        }
        kit::popover(ui, popup, button, false, field.title(), POPUP_W, |ui| {
            let mut text: String = ui.data(|d| d.get_temp(popup)).unwrap_or_default();
            // Read before the text field sees the keys.
            let all = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
            let one = ui.input(|i| i.key_pressed(Key::Enter));
            let escape = ui.input(|i| i.key_pressed(Key::Escape));
            let valid = field.event(&text, index, false, self.policy).is_some();
            let mut apply = (valid && (one || all)).then_some(all);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let opts = kit::FieldOpts { width: POPUP_W - 2.0 * (APPLY + 6.0), height: APPLY, invalid: !valid, left: 10, right: 10, commit: &|_| None, tip: "", placeholder: "" };
                let edit = kit::text_field(ui, opts, |_| {}, &mut text, |_| {});
                // Repeated until it sticks: the popup's first (sizing) frame cannot take the focus.
                if ui.data(|d| d.get_temp::<bool>(popup.with("focus"))).unwrap_or(false) {
                    if edit.has_focus() {
                        ui.data_mut(|d| d.remove::<bool>(popup.with("focus")));
                    }
                    edit.request_focus();
                    let mut state = egui::TextEdit::load_state(ui.ctx(), edit.id).unwrap_or_default();
                    let end = egui::text::CCursor::new(text.chars().count());
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), end)));
                    state.store(ui.ctx(), edit.id);
                }
                ui.add_enabled_ui(valid, |ui| {
                    if kit::filled_button(ui, "check", "Apply (Enter)", vec2(APPLY, APPLY), 16.0, 8).clicked() {
                        apply = Some(false);
                    }
                    let following = kit::ibtn_sized(ui, "apply-following", "Apply to following identical measures (Ctrl+Enter)", false, egui::Vec2::splat(APPLY), 16.0);
                    ui.painter().rect_stroke(following.rect, CornerRadius::same(8), Stroke::new(1.0_f32, theme::BORDER_STRONG), StrokeKind::Inside);
                    if following.clicked() {
                        apply = Some(true);
                    }
                });
            });
            ui.horizontal_wrapped(|ui| {
                if let (Field::Tempo, Some(_)) = (field, &c.fitted) {
                    let shown = format_bpm(c.effective);
                    let link = egui::RichText::new(format!("Measured: {shown}")).size(12.0).color(theme::accent());
                    if ui.add(egui::Label::new(link).sense(Sense::click())).tip("Fill the field").clicked() {
                        text = shown;
                    }
                    kit::hint(ui, "\u{b7}");
                }
                let n = field.following(measures, index);
                kit::hint(ui, &format!("{n} following identical measure{}", if n == 1 { "" } else { "s" }));
            });
            if let Some(propagate) = apply {
                events.extend(field.event(&text, index, propagate, self.edit_policy(ui)));
            }
            ui.data_mut(|d| {
                d.insert_temp(popup, text);
                d.remove::<bool>(crate::kit::uid(kit::KEY_USED));
            });
            if escape || apply.is_some() {
                kit::close(ui.ctx(), popup);
                // The app's own Enter / Escape shortcuts must not see these.
                ui.input_mut(|i| {
                    i.consume_key(Modifiers::NONE, Key::Escape);
                    i.consume_key(Modifiers::NONE, Key::Enter);
                });
            }
        });
    }
}
