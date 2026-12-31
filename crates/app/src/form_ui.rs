//! New-project form: the state machine (pure, tested) and its egui rendering.

use std::path::{Path, PathBuf};

use egui::epaint::StrokeKind;
use egui::{Align, Align2, Color32, CornerRadius, FontFamily, FontId, Frame, Key, Layout, Margin, Pos2, Rect, RichText, ScrollArea, Sense, Shape, Stroke, Ui, Vec2};
use fretscribe_core::{TimeSignature, TrackRole};
use fretscribe_import::Bars;
use fretscribe_ui::kit::{self, dropdown, fix_size, pill, text_field, Dd, FieldOpts};
use fretscribe_ui::theme;

use crate::form::{
    guess_role, normalise_number, normalise_time_sig, normalise_tuning, parse_tuning, preset_texts, time_sig_choice, FormErrors, FormValues, Instrument, Notation, Validated, AUTO, MAX_CAPO,
    SIGNATURES,
};
use crate::import_form::ImportPanel;
use fretscribe_analysis::harmony::{TempoHint, TEMPO_PLACEHOLDER, TEMPO_TIP};
use fretscribe_ui::kit::Tip as _;

const PANEL_W: f32 = 760.0;
const PANEL_PAD: f32 = 32.0;
const COL_GAP: f32 = 16.0;
const FIELD_H: f32 = 40.0;
const SMALL_R: u8 = 6;
const ROUND: CornerRadius = CornerRadius::same(SMALL_R);
/// Gap between a field's border and a dropdown inside it, equal to the one above and below (28 px in 38 + stroke).
const PAD: i8 = 5;
const ROLES: [TrackRole; 4] = [TrackRole::Guitar, TrackRole::Bass, TrackRole::Drums, TrackRole::Other];
const REFERENCE_NOTE: &str = "Offset from A = 440 Hz, limited to +/-50 cents (a semitone shift or a capo reads about 0).";

#[derive(Clone, Debug)]
pub enum FormAction {
    Create(Box<Validated>),
    Cancel,
    AddTrackRequested,
    PickMain,
}

pub struct FormState {
    values: FormValues,
    main_role: TrackRole,
    main_readable: bool,
    name_from_tags: bool,
    estimating: bool,
    bpm_candidates: Vec<(f64, f64)>,
    reference: Option<(f32, f32, f32)>,
    panel_h: f32,
    /// Notes to import: the tempo, signature, tuning and capo come from them unless the form says otherwise.
    pub import: Option<ImportPanel>,
}

fn role_label(role: TrackRole) -> &'static str {
    match role {
        TrackRole::Guitar => "Guitar",
        TrackRole::Bass => "Bass",
        TrackRole::Drums => "Drums",
        TrackRole::Other => "Other",
    }
}

fn instrument_label(i: Instrument) -> &'static str {
    match i {
        Instrument::Guitar => "Guitar",
        Instrument::Bass => "Bass",
    }
}

fn chip_text(value: f64) -> String {
    format!("~{value:.0}")
}

fn field_text(value: f64) -> String {
    format!("{value:.1}")
}

fn reference_hint(cents: f32, confidence: f32) -> String {
    let low = if confidence < 0.3 { " (low confidence)" } else { "" };
    format!("Main track: {cents:+.0} cents{low}")
}

impl FormState {
    pub fn new(main_path: PathBuf, suggested_name: String, name_from_tags: bool) -> Self {
        let instrument = Instrument::default();
        let values = FormValues {
            name: suggested_name,
            bpm: String::new(),
            time_sig: AUTO.to_owned(),
            reference_hz: "440.0".to_owned(),
            tuning: default_tuning(instrument),
            instrument,
            capo: 0,
            main_path,
            extra: Vec::new(),
        };
        Self { values, main_role: TrackRole::Guitar, main_readable: true, name_from_tags, estimating: false, bpm_candidates: Vec::new(), reference: None, panel_h: 0.0, import: None }
    }

    pub fn set_main(&mut self, path: PathBuf) {
        self.main_readable = path.is_file();
        self.values.main_path = path;
    }

    pub fn add_track(&mut self, path: PathBuf) {
        if self.values.main_path.as_os_str().is_empty() {
            return self.set_main(path);
        }
        if path == self.values.main_path || self.values.extra.iter().any(|(p, _)| *p == path) {
            return;
        }
        let role = path.file_name().map_or(TrackRole::Other, |n| guess_role(&n.to_string_lossy()));
        self.values.extra.push((path, role));
    }

    pub fn set_main_readable(&mut self, readable: bool) {
        self.main_readable = readable;
    }

    /// Main track first.
    pub fn tracks(&self) -> Vec<(PathBuf, TrackRole)> {
        if self.values.main_path.as_os_str().is_empty() {
            return Vec::new();
        }
        std::iter::once((self.values.main_path.clone(), self.main_role)).chain(self.values.extra.iter().cloned()).collect()
    }

    pub fn set_estimating(&mut self, estimating: bool) {
        self.estimating = estimating;
    }

    /// Estimates only feed the chips: no field is ever written by an arriving estimate.
    pub fn set_bpm_candidates(&mut self, candidates: Vec<(f64, f64)>) {
        self.bpm_candidates = candidates.into_iter().map(|(bpm, score)| (bpm.round(), score)).collect();
    }

    pub fn set_reference_estimate(&mut self, cents: f32, a4_hz: f32, confidence: f32) {
        self.reference = Some((cents, a4_hz.round(), confidence));
    }

    #[allow(clippy::result_large_err)]
    pub fn validated(&self) -> Result<Validated, FormErrors> {
        let mut v = self.values.validate(self.main_readable)?;
        if let Some(p) = &self.import {
            let import = p.preview.clone().map_err(|_| FormErrors::default())?;
            let first = import.project.measures.first();
            let signatures = p.options.bars == Bars::Change;
            v.tempo = first.filter(|_| p.options.tempo).map_or(v.tempo, |m| TempoHint::Steady(m.tempo_bpm));
            // The notes were laid out on one signature: the measures must be found with it.
            v.time_sig = first.filter(|_| signatures).map(|m| m.time_sig).or(v.time_sig).or(Some(TimeSignature::COMMON));
            (v.tuning, v.capo) = (import.project.tuning.clone(), import.project.capo);
            v.notation = Some(Notation { import, tempo: p.options.tempo, signatures, file: p.file_name.clone() });
        }
        Ok(v)
    }

    fn set_instrument(&mut self, instrument: Instrument) {
        if self.values.instrument != instrument {
            self.values.instrument = instrument;
            self.values.tuning = default_tuning(instrument);
        }
    }

    pub fn show(&mut self, ui: &mut Ui) -> Option<FormAction> {
        if let Some(p) = &mut self.import {
            let sig = time_sig_choice(&self.values.time_sig).ok().flatten().unwrap_or(TimeSignature::COMMON);
            p.refresh(vec![sig], None);
        }
        let popup_open = kit::any_open(ui.ctx()) || egui::Popup::is_any_open(ui.ctx());
        let validated = self.validated();
        let errors = validated.as_ref().err().cloned().unwrap_or_default();
        let avail_h = ui.available_height();
        let mut action = None;
        ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
            ui.add_space(((avail_h - self.panel_h) / 2.0).max(COL_GAP));
            ui.vertical_centered(|ui| {
                let frame = Frame::new()
                    .fill(theme::PANEL_BG)
                    .stroke(Stroke::new(1.0_f32, theme::BORDER))
                    .corner_radius(CornerRadius::same(theme::PANEL_RADIUS))
                    .inner_margin(Margin::same(PANEL_PAD as i8))
                    .shadow(theme::DIALOG_SHADOW);
                let out = frame.show(ui, |ui| {
                    ui.set_width(PANEL_W - 2.0 * PANEL_PAD - 2.0);
                    ui.with_layout(Layout::top_down(Align::Min), |ui| self.panel(ui, &errors, validated.is_ok())).inner
                });
                self.panel_h = out.response.rect.height();
                action = out.inner;
            });
        });
        let used = ui.data_mut(|d| d.remove_temp::<bool>(kit::uid(kit::KEY_USED))).unwrap_or(false);
        let (enter, esc) = ui.input(|i| (i.key_pressed(Key::Enter) && !used, i.key_pressed(Key::Escape) && !used));
        match (action, validated) {
            (None, Ok(v)) if enter => Some(FormAction::Create(Box::new(v))),
            (None, _) if esc && !popup_open => Some(FormAction::Cancel),
            (action, _) => action,
        }
    }

    fn panel(&mut self, ui: &mut Ui, errors: &FormErrors, valid: bool) -> Option<FormAction> {
        let inner = ui.available_width();
        let mut action = None;
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui.heading("New project");
        ui.add_space(24.0);

        label(ui, "Project name");
        let hint_text = if self.name_from_tags { "From the file's tags" } else { "" };
        let name = text_field(ui, opts(inner, errors.name.is_some(), 12, &|t| (t.trim() != t).then(|| t.trim().to_owned())), |_| {}, &mut self.values.name, |_| {});
        self.name_from_tags &= !name.changed();
        hint(ui, errors.name.as_deref(), hint_text);
        ui.add_space(24.0);

        ui.label(RichText::new("Tracks").font(FontId::new(14.0, theme::medium())).color(theme::LABEL));
        ui.add_space(8.0);
        action = self.tracks_ui(ui, inner, errors.main_file.as_deref()).or(action);
        ui.add_space(24.0);

        let from_file = self.import.as_ref().map(|p| (p.options.tempo, p.options.bars == Bars::Change));
        if let Some(p) = &mut self.import {
            ui.label(RichText::new("Notation").font(FontId::new(14.0, theme::medium())).color(theme::LABEL));
            ui.add_space(8.0);
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 4.0);
                p.ui(ui, false);
            });
            ui.add_space(24.0);
        }
        let spans = [span(inner, 2.0), span(inner, 2.0), span(inner, 2.0)];
        row(ui, &spans, |i, ui, w| match (i, from_file) {
            (0, Some((true, _))) => note_from_file(ui, "Tempo"),
            (0, _) => self.bpm_ui(ui, w, errors.bpm.as_deref()),
            (1, Some((_, true))) => note_from_file(ui, "Time signature"),
            (1, _) => self.time_sig_ui(ui, w, errors.time_sig.as_deref()),
            _ => self.reference_ui(ui, w, errors.reference.as_deref()),
        });
        ui.add_space(20.0);
        if from_file.is_some() {
            note_from_file(ui, "Tuning and capo");
        } else {
            row(ui, &[span(inner, 4.0), span(inner, 2.0)], |i, ui, w| match i {
                0 => self.tuning_ui(ui, w, errors.tuning.as_deref()),
                _ => self.capo_ui(ui, w),
            });
        }
        ui.add_space(24.0);

        ui.painter().hline(ui.cursor().x_range(), ui.cursor().top(), Stroke::new(1.0_f32, theme::BORDER));
        ui.add_space(20.0);
        ui.allocate_ui_with_layout(Vec2::new(inner, 40.0), Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            if button(ui, "Create project", true, valid).clicked() {
                action = self.validated().ok().map(|v| FormAction::Create(Box::new(v))).or(action.take());
            }
            if button(ui, "Cancel", false, true).clicked() {
                action = Some(FormAction::Cancel);
            }
        });
        action
    }

    fn tracks_ui(&mut self, ui: &mut Ui, inner: f32, main_error: Option<&str>) -> Option<FormAction> {
        let mut remove = None;
        let main_path = self.values.main_path.clone();
        if main_path.as_os_str().is_empty() {
            hint(ui, main_error, "");
            ui.add_space(8.0);
            return button(ui, "Choose the main audio file", false, true).clicked().then_some(FormAction::PickMain);
        }
        track_row(ui, inner, &main_path, Some(&mut self.main_role), true, &mut remove, 0);
        for (i, (path, role)) in self.values.extra.iter_mut().enumerate() {
            ui.add_space(8.0);
            track_row(ui, inner, path, Some(role), false, &mut remove, i + 1);
        }
        if let Some(i) = remove {
            self.values.extra.remove(i - 1);
        }
        if main_error.is_some() {
            hint(ui, main_error, "");
        }
        ui.add_space(8.0);
        add_track_button(ui).then_some(FormAction::AddTrackRequested)
    }

    fn bpm_ui(&mut self, ui: &mut Ui, w: f32, error: Option<&str>) {
        label(ui, "Tempo");
        let chips: Vec<String> = self.bpm_candidates.iter().map(|c| chip_text(c.0)).collect();
        let mut picked = None;
        let opts = FieldOpts { tip: TEMPO_TIP, placeholder: TEMPO_PLACEHOLDER, ..opts(w, error.is_some(), 12, &|_| None) };
        text_field(
            ui,
            opts,
            |_| {},
            &mut self.values.bpm,
            |ui| {
                picked = estimate_ui(ui, &chips, self.estimating, "Estimated tempo, click to use it");
            },
        );
        if let Some((bpm, _)) = picked.and_then(|i| self.bpm_candidates.get(i)) {
            self.values.bpm = field_text(*bpm);
        }
        hint(ui, error, "Click the estimate to use it");
    }

    fn time_sig_ui(&mut self, ui: &mut Ui, w: f32, error: Option<&str>) {
        label(ui, "Time signature");
        let choices: Vec<&str> = std::iter::once(AUTO).chain(SIGNATURES).collect();
        let items: Vec<String> = choices.iter().copied().map(str::to_owned).collect();
        let selected = choices.iter().position(|s| *s == self.values.time_sig);
        let mut picked = None;
        let opts = opts(w, error.is_some(), 12, &normalise_time_sig);
        text_field(
            ui,
            opts,
            |_| {},
            &mut self.values.time_sig,
            |ui| {
                picked = dropdown(ui, "sig", "", Some(28.0), &items, selected, Dd::RIGHT);
            },
        );
        if let Some(i) = picked {
            self.values.time_sig = choices[i].to_owned();
        }
        hint(ui, error, "Editable per measure later");
    }

    fn reference_ui(&mut self, ui: &mut Ui, w: f32, error: Option<&str>) {
        label(ui, "Frequency reference");
        let chip = self.reference.filter(|r| r.2 > 0.0).map(|r| chip_text(f64::from(r.1)));
        let mut picked = None;
        let opts = opts(w, error.is_some(), 12, &|t| normalise_number(t, 1));
        text_field(
            ui,
            opts,
            |ui| drop(ui.label(RichText::new("A =").color(theme::HINT))),
            &mut self.values.reference_hz,
            |ui| {
                picked = estimate_ui(ui, chip.as_slice(), self.estimating, REFERENCE_NOTE);
                ui.label(RichText::new("Hz").color(theme::HINT));
            },
        );
        if let (Some(_), Some((_, hz, _))) = (picked, self.reference) {
            self.values.reference_hz = field_text(f64::from(hz));
        }
        let default = self.reference.map_or_else(|| "Estimated from the main track".to_owned(), |(c, _, conf)| reference_hint(c, conf));
        hint(ui, error, &default);
    }

    fn tuning_ui(&mut self, ui: &mut Ui, w: f32, error: Option<&str>) {
        label(ui, "Tuning");
        let instrument = self.values.instrument;
        let name = parse_tuning(&self.values.tuning, instrument).map(|t| t.name).unwrap_or_default();
        let presets = preset_texts(instrument);
        let items: Vec<String> = presets.iter().map(|p| p.0.to_owned()).collect();
        let preset_sel = presets.iter().position(|p| p.1 == self.values.tuning);
        let (mut inst_pick, mut preset_pick) = (None, None);
        let instruments = [Instrument::Guitar, Instrument::Bass].map(|i| instrument_label(i).to_owned());
        let inst_sel = [Instrument::Guitar, Instrument::Bass].iter().position(|i| *i == instrument);
        let normalise = |t: &str| normalise_tuning(t, instrument);
        let opts = opts(w, error.is_some(), PAD, &normalise);
        let lead = |ui: &mut Ui| inst_pick = dropdown(ui, "instrument", instrument_label(instrument), None, &instruments, inst_sel, Dd { reset: Some(0), ..Dd::LEFT });
        text_field(ui, opts, lead, &mut self.values.tuning, |ui| {
            preset_pick = dropdown(ui, "preset", "", Some(28.0), &items, preset_sel, Dd::RIGHT);
            ui.label(RichText::new(&name).small().color(theme::HINT));
        });
        if let Some(i) = inst_pick {
            self.set_instrument([Instrument::Guitar, Instrument::Bass][i]);
        }
        if let Some(i) = preset_pick {
            self.values.tuning.clone_from(&presets[i].1);
        }
        hint(ui, error, "Type note names from the lowest string to the highest (e.g. DADGAD)");
    }

    fn capo_ui(&mut self, ui: &mut Ui, w: f32) {
        label(ui, "Capo");
        let capo = &mut self.values.capo;
        let frame = Frame::new().fill(theme::INPUT_BG).stroke(Stroke::new(1.0_f32, theme::BORDER)).corner_radius(CornerRadius::same(theme::CONTROL_RADIUS)).inner_margin(Margin {
            left: 12,
            right: 6,
            top: 0,
            bottom: 0,
        });
        frame.show(ui, |ui| {
            fix_size(ui, Vec2::new(w - 20.0, FIELD_H - 2.0));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if step_button(ui, "+").clicked() {
                    *capo = (*capo + 1).min(MAX_CAPO);
                }
                if step_button(ui, "\u{2212}").clicked() {
                    *capo = capo.saturating_sub(1);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.label(capo.to_string()));
            });
        });
    }
}

fn note_from_file(ui: &mut Ui, what: &str) {
    label(ui, what);
    hint(ui, None, "From the file");
}

fn default_tuning(instrument: Instrument) -> String {
    preset_texts(instrument).into_iter().next().map(|p| p.1).unwrap_or_default()
}

fn span(inner: f32, n: f32) -> f32 {
    let col = (inner - 5.0 * COL_GAP) / 6.0;
    n * col + (n - 1.0) * COL_GAP
}

fn text_w(ui: &Ui, text: &str, size: f32) -> f32 {
    ui.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), FontId::new(size, FontFamily::Proportional), Color32::WHITE).size().x)
}

fn opts<'a>(width: f32, invalid: bool, left: i8, commit: &'a dyn Fn(&str) -> Option<String>) -> FieldOpts<'a> {
    FieldOpts { width, height: FIELD_H, invalid, left, right: PAD, commit, tip: "", placeholder: "" }
}

fn row(ui: &mut Ui, widths: &[f32], mut column: impl FnMut(usize, &mut Ui, f32)) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = COL_GAP;
        for (i, &w) in widths.iter().enumerate() {
            ui.allocate_ui_with_layout(Vec2::new(w, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(w);
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                column(i, ui, w);
            });
        }
    });
}

fn label(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(FontId::new(14.0, theme::medium())).color(theme::LABEL));
    ui.add_space(6.0);
}

fn hint(ui: &mut Ui, error: Option<&str>, text: &str) {
    let (text, color) = error.map_or((text, theme::HINT), |e| (e, theme::ERROR));
    if !text.is_empty() {
        ui.add_space(6.0);
        ui.add(egui::Label::new(RichText::new(text).small().color(color)).wrap());
    }
}

/// Chip (first estimate) joined to a dropdown of the others, or a spinner while waiting; placed
/// right to left. Returns the picked index.
fn estimate_ui(ui: &mut Ui, chips: &[String], spinner: bool, tip: &str) -> Option<usize> {
    let Some(first) = chips.first() else {
        if spinner {
            ui.add(egui::Spinner::new().size(14.0).color(theme::accent()));
        }
        return None;
    };
    let joined = chips.len() > 1;
    let chip_radius = if joined { CornerRadius { nw: SMALL_R, sw: SMALL_R, ne: 0, se: 0 } } else { ROUND };
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let mut picked = None;
        if joined {
            let radius = CornerRadius { nw: 0, sw: 0, ne: SMALL_R, se: SMALL_R };
            picked = dropdown(ui, "estimates", "", Some(24.0), &chips[1..], None, Dd { height: 28.0, radius, right: true, reset: None }).map(|i| i + 1);
            ui.add_space(-1.0);
        }
        let w = text_w(ui, first, 13.0) + 16.0;
        let chip = pill(ui, Vec2::new(w, 28.0), chip_radius, theme::PANEL_BG, theme::accent(), true, |p, r| {
            p.text(r.center(), Align2::CENTER_CENTER, first, kit::medium13(), theme::accent());
        });
        chip.tip(tip).clicked().then_some(0).or(picked)
    })
    .inner
}

fn step_button(ui: &mut Ui, text: &str) -> egui::Response {
    pill(ui, Vec2::splat(28.0), ROUND, theme::PANEL_BG, theme::BORDER, true, |p, r| {
        p.text(r.center(), Align2::CENTER_CENTER, text, FontId::new(16.0, FontFamily::Proportional), theme::TEXT);
    })
}

fn button(ui: &mut Ui, text: &str, filled: bool, enabled: bool) -> egui::Response {
    let w = text_w(ui, text, 14.0) + if filled { 44.0 } else { 40.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 40.0), if enabled { Sense::click() } else { Sense::hover() });
    let (fill, edge, fg) = match (filled, enabled) {
        (true, true) => (if resp.hovered() { theme::accent_hover() } else { theme::accent() }, Color32::TRANSPARENT, theme::accent_text_on()),
        (true, false) => (theme::accent().gamma_multiply(0.3), Color32::TRANSPARENT, theme::accent_text_on().gamma_multiply(0.6)),
        (false, _) => (if resp.hovered() { theme::BORDER } else { Color32::TRANSPARENT }, theme::BORDER_STRONG, theme::TEXT),
    };
    let p = ui.painter();
    p.rect(rect, CornerRadius::same(theme::CONTROL_RADIUS), fill, Stroke::new(1.0_f32, edge), StrokeKind::Inside);
    p.text(rect.center(), Align2::CENTER_CENTER, text, FontId::new(14.0, theme::medium()), fg);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// `index` 0 is the main track; clicking remove stores it in `remove`.
fn track_row(ui: &mut Ui, inner: f32, path: &Path, role: Option<&mut TrackRole>, main: bool, remove: &mut Option<usize>, index: usize) {
    let edge = if main { theme::accent() } else { theme::BORDER };
    Frame::new().fill(theme::INPUT_BG).stroke(Stroke::new(1.0_f32, edge)).corner_radius(CornerRadius::same(theme::CONTROL_RADIUS)).inner_margin(Margin { left: 12, right: 8, top: 0, bottom: 0 }).show(
        ui,
        |ui| {
            fix_size(ui, Vec2::new(inner - 22.0, 42.0));
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (icon, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                let colour = if main { theme::accent() } else { theme::HINT };
                ui.painter().circle_stroke(icon.center(), 7.0, Stroke::new(1.8_f32, colour));
                if main {
                    ui.painter().circle_filled(icon.center(), 3.0, colour);
                }
                let label_w = inner - 22.0 - 20.0 - 40.0 - 112.0 - 28.0 - 12.0 * 4.0;
                ui.allocate_ui_with_layout(Vec2::new(label_w, 30.0), Layout::left_to_right(Align::Center), |ui| {
                    fix_size(ui, Vec2::new(label_w, 30.0));
                    ui.add(egui::Label::new(RichText::new(path.to_string_lossy()).family(theme::mono()).size(12.5)).truncate());
                });
                let (tag, _) = ui.allocate_exact_size(Vec2::new(40.0, 20.0), Sense::hover());
                if main {
                    ui.painter().text(tag.left_center(), Align2::LEFT_CENTER, "MAIN", FontId::new(11.0, theme::medium()), theme::accent());
                }
                if let Some(role) = role {
                    let items = ROLES.map(|r| role_label(r).to_owned());
                    let selected = ROLES.iter().position(|r| r == role);
                    let style = Dd { height: 30.0, radius: ROUND, right: false, reset: ROLES.iter().position(|r| *r == TrackRole::Guitar) };
                    if let Some(i) = dropdown(ui, &format!("role{index}"), role_label(*role), Some(112.0), &items, selected, style) {
                        *role = ROLES[i];
                    }
                }
                let (x, resp) = ui.allocate_exact_size(Vec2::splat(28.0), if main { Sense::hover() } else { Sense::click() });
                if !main {
                    let c = x.center();
                    let colour = if resp.hovered() { theme::TEXT } else { theme::HINT };
                    for (a, b) in [(-1.0, -1.0), (-1.0, 1.0)] {
                        ui.painter().line_segment([c + Vec2::new(a, b) * 5.0, c - Vec2::new(a, b) * 5.0], Stroke::new(1.8_f32, colour));
                    }
                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        *remove = Some(index);
                    }
                }
            });
        },
    );
}

fn rounded_rect_path(r: Rect, radius: f32) -> Vec<Pos2> {
    let corners = [
        (r.right_top(), -1.0, 1.0, -std::f32::consts::FRAC_PI_2),
        (r.right_bottom(), -1.0, -1.0, 0.0),
        (r.left_bottom(), 1.0, -1.0, std::f32::consts::FRAC_PI_2),
        (r.left_top(), 1.0, 1.0, std::f32::consts::PI),
    ];
    let mut points = Vec::new();
    for (corner, dx, dy, start) in corners {
        let centre = corner + Vec2::new(dx, dy) * radius;
        points.extend((0..=6).map(|k| centre + Vec2::angled(start + k as f32 / 6.0 * std::f32::consts::FRAC_PI_2) * radius));
    }
    points.push(points[0]);
    points
}

fn add_track_button(ui: &mut Ui) -> bool {
    let w = text_w(ui, "Add track", 13.0) + 12.0 + 14.0 + 6.0 + 12.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(theme::CONTROL_RADIUS), theme::BORDER.gamma_multiply(0.5));
    }
    p.extend(Shape::dashed_line(&rounded_rect_path(rect.shrink(0.5), 8.0), Stroke::new(1.0_f32, theme::BORDER_STRONG), 4.0, 3.0));
    let c = Pos2::new(rect.left() + 12.0 + 7.0, rect.center().y);
    let plus = Stroke::new(2.0_f32, theme::accent());
    p.hline(c.x - 5.0..=c.x + 5.0, c.y, plus);
    p.vline(c.x, c.y - 5.0..=c.y + 5.0, plus);
    p.text(Pos2::new(c.x + 7.0 + 6.0, c.y), Align2::LEFT_CENTER, "Add track", kit::medium13(), theme::TEXT);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/app/form_ui.rs"]
mod tests;
