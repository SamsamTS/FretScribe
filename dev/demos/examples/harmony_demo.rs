//! Judges `analysis::harmony` on a real file: spectrogram, measure grid, chord, key and tempo rows.
//!
//! cargo run --release -p fretscribe-demos --example harmony_demo -- --audio song.flac
//!   [--bpm 112 | 55-72] [--meter auto|2/4|3/4|4/4|6/8] [--first sec] [--pin sec]... [--start 30] [--seconds 60]
//!   [--ref auto|440|432] [--lut Heat] [--print] [--screenshot out.png]
//!
//! Space plays, a click seeks, wheel scrolls, Ctrl + wheel zooms.

mod shared;

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::Instant;

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Key, Rect, Sense, Stroke};
use fretscribe_analysis::beatfit::{estimate_tempo, fit_measures, onset_envelope};
use fretscribe_analysis::harmony::{analyse_harmony, chord_label, HarmonyOptions, HarmonyResult, MeterHint, TempoHint, TEMPO_PLACEHOLDER, TEMPO_TIP};
use fretscribe_analysis::{compute_spectrogram, Levels, Lut, Spectrogram, SpectrogramParams, APP_GAMMA};
use fretscribe_audio::{decode_file, DecodedAudio, Player, PreparedAudio, PreparedTrack};
use fretscribe_core::{generate_measures, PitchRef, TimeSignature, Tuning};
use fretscribe_core::{Harmony, NO_CHORD};
use fretscribe_ui::grid::{confidence_color, LineBatch};
use fretscribe_ui::spectro::{SpectroCache, SpectroStyle, SpectrogramView};
use fretscribe_ui::theme;
use fretscribe_ui::tracks::{blocks, LaneHarmony};
use fretscribe_ui::view::{PitchView, TimelineView, MAX_PIXELS_PER_SEC, MIN_PIXELS_PER_SEC};

const PITCH: PitchView = PitchView { min_midi: 38.0, max_midi: 90.0 };
const ROW_H: f32 = 30.0;
const TEMPO_H: f32 = 60.0;
const METERS: [(&str, Option<(u8, u8)>); 5] = [("auto", None), ("2/4", Some((2, 4))), ("3/4", Some((3, 4))), ("4/4", Some((4, 4))), ("6/8", Some((6, 8)))];

struct Args {
    audio: PathBuf,
    bpm: String,
    meter: usize,
    first: Option<f64>,
    pins: Vec<f64>,
    region: (f64, Option<f64>),
    pitch_ref: Option<PitchRef>,
    lut: String,
    print: bool,
    screenshot: Option<PathBuf>,
}

fn parse() -> Result<Args, String> {
    let mut a = Args { audio: PathBuf::new(), bpm: String::new(), meter: 0, first: None, pins: Vec::new(), region: (0.0, None), pitch_ref: None, lut: "Heat".into(), print: false, screenshot: None };
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        if flag == "--print" {
            a.print = true;
            continue;
        }
        let value = args.next().ok_or(format!("{flag} needs a value"))?;
        let number = || value.parse::<f64>().map_err(|_| format!("{flag}: {value}"));
        match flag.as_str() {
            "--audio" => a.audio = value.clone().into(),
            "--bpm" => {
                value.parse::<TempoHint>().map_err(|e| format!("--bpm {value}: {e}"))?;
                a.bpm = value.clone();
            }
            "--meter" => a.meter = METERS.iter().position(|m| m.0 == value).ok_or(format!("--meter {value}"))?,
            "--first" => a.first = Some(number()?),
            "--pin" => a.pins.push(number()?),
            "--start" => a.region.0 = number()?,
            "--seconds" => a.region.1 = Some(number()?),
            "--ref" if value == "auto" => {}
            "--ref" => a.pitch_ref = Some(PitchRef::new(number()? as f32).map_err(|e| e.to_string())?),
            "--lut" => a.lut = value.clone(),
            "--screenshot" => a.screenshot = Some(value.clone().into()),
            _ => return Err(format!("unknown argument {flag}")),
        }
    }
    if a.audio.as_os_str().is_empty() {
        return Err("--audio is required".into());
    }
    Ok(a)
}

struct Analysis {
    result: HarmonyResult,
    /// Measure starts of `beatfit` alone: constant tempo grid, then `fit_measures`.
    onsets_only: Vec<f64>,
    seconds: f64,
}

fn run_analysis(audio: &DecodedAudio, opts: &HarmonyOptions) -> Analysis {
    let started = Instant::now();
    let result = analyse_harmony(&audio.mono, audio.sample_rate, opts);
    let seconds = started.elapsed().as_secs_f64();

    let (start, end) = opts.region.unwrap_or((0.0, audio.duration_sec));
    let env = onset_envelope(&audio.mono, audio.sample_rate);
    let sig = result.meter.first().map_or(TimeSignature::COMMON, |m| m.sig);
    let estimate = |range| estimate_tempo(&env, range).first().map(|c| c.0);
    let bpm = match opts.tempo {
        TempoHint::Steady(bpm) => Some(bpm),
        TempoHint::Range(slow, fast) => estimate((slow, fast)),
        TempoHint::Auto => estimate((40.0, 200.0)),
    };
    let first = result.beats.first().map_or(start, |b| b.time_sec);
    let onsets_only = bpm.map_or_else(Vec::new, |bpm| {
        let measures = generate_measures(first, end, bpm, sig, &mut 1);
        fit_measures(&env, &measures, 0.5).iter().map(|f| f.new_start_sec).collect()
    });
    Analysis { result, onsets_only, seconds }
}

fn print(r: &HarmonyResult) {
    println!("reference {:+.1} cents, meter {:?}", r.reference_cents, r.meter);
    for (i, (b, t)) in r.beats.iter().zip(&r.tempo_curve).enumerate() {
        let bar = r.downbeats.iter().position(|d| d.beat_index == i).map_or(String::new(), |n| format!("| {}", n + 1));
        let chord = b.chord.map_or_else(|| "N".into(), |c| chord_label(c, b.key));
        println!("{i:4} {:8.2}s {:6.1} bpm  {chord:7} {:.2}  {} {:.2} {bar}", b.time_sec, t.1, b.chord_confidence, fretscribe_analysis::harmony::key_label(b.key), b.key_confidence);
    }
}

struct Demo {
    args: Args,
    audio: Arc<DecodedAudio>,
    spectrogram: Spectrogram,
    cache: SpectroCache,
    style: SpectroStyle,
    tuning: Tuning,
    view: Option<TimelineView>,
    pending: Option<Receiver<Analysis>>,
    analysis: Option<Analysis>,
    player: Option<Player>,
    threshold: f32,
    show_onsets_only: bool,
    frames: u32,
}

impl Demo {
    fn options(&self) -> HarmonyOptions {
        HarmonyOptions {
            meter: METERS[self.args.meter].1.map_or(MeterHint::Auto, |(n, d)| MeterHint::Fixed(TimeSignature::new(n, d))),
            first_downbeat: self.args.first,
            barlines: self.args.pins.clone(),
            pitch_ref: self.args.pitch_ref,
            region: Some(self.region()),
            tempo: self.args.bpm.parse().unwrap_or_default(),
            ..Default::default()
        }
    }

    fn region(&self) -> (f64, f64) {
        let start = self.args.region.0;
        (start, self.args.region.1.map_or(self.audio.duration_sec, |s| start + s))
    }

    fn analyse(&mut self, ctx: &egui::Context) {
        let (sender, receiver) = mpsc::channel();
        let (audio, opts, ctx) = (self.audio.clone(), self.options(), ctx.clone());
        std::thread::spawn(move || {
            let _ = sender.send(run_analysis(&audio, &opts));
            ctx.request_repaint();
        });
        self.pending = Some(receiver);
    }

    fn panel(&mut self, ui: &mut egui::Ui) {
        let mut rerun = false;
        ui.label("BPM");
        let field = ui.add(egui::TextEdit::singleline(&mut self.args.bpm).hint_text(TEMPO_PLACEHOLDER)).on_hover_text(TEMPO_TIP);
        rerun |= field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if let Err(e) = self.args.bpm.parse::<TempoHint>() {
            ui.colored_label(Color32::LIGHT_RED, format!("Type {e}"));
        }
        ui.label("Meter");
        ui.horizontal(|ui| {
            for (i, (name, _)) in METERS.iter().enumerate() {
                rerun |= ui.selectable_value(&mut self.args.meter, i, *name).changed();
            }
        });
        ui.horizontal(|ui| {
            if let Some(p) = self.player.as_ref().map(Player::position_sec) {
                if ui.button("Measure 1 at playhead").clicked() {
                    self.args.first = Some(p);
                    rerun = true;
                }
                if ui.button("Barline at playhead").clicked() {
                    self.args.pins.push(p);
                    rerun = true;
                }
            }
        });
        let set = self.args.first.iter().chain(&self.args.pins).map(|s| format!("{s:.2}")).collect::<Vec<_>>();
        if !set.is_empty() && ui.button(format!("Clear points: {} s", set.join(", "))).clicked() {
            (self.args.first, self.args.pins) = (None, Vec::new());
            rerun = true;
        }
        rerun |= ui.button("Analyse again").clicked();
        if rerun && self.pending.is_none() {
            self.analyse(ui.ctx());
        }
        if self.pending.is_some() {
            ui.spinner();
        }
        if let Some(a) = &self.analysis {
            ui.label(format!("analysed in {:.2} s", a.seconds));
            ui.label(format!("reference {:+.1} cents", a.result.reference_cents));
            if let Some(bpm) = a.result.alternative_bpm {
                ui.label(format!("also plausible: {bpm:.0} BPM"));
            }
            for m in &a.result.meter {
                ui.label(format!("{}/{}  {:.0}%", m.sig.numerator, m.sig.denominator, 100.0 * m.confidence));
            }
        }
        ui.separator();
        ui.add(egui::Slider::new(&mut self.threshold, 0.0..=1.0).text("confidence"));
        ui.checkbox(&mut self.show_onsets_only, "Show onsets-only grid");
        ui.separator();
        let mut levels = (self.style.levels.black, self.style.levels.white);
        ui.add(egui::Slider::new(&mut levels.0, 0.0..=1.0).text("black"));
        ui.add(egui::Slider::new(&mut levels.1, 0.0..=1.0).text("white"));
        self.style.levels = Levels::new(levels.0, levels.1);
        ui.horizontal_wrapped(|ui| {
            for lut in Lut::builtins() {
                if ui.selectable_label(self.style.lut.name == lut.name, &lut.name).clicked() {
                    self.style.lut = Arc::new(lut.clone());
                }
            }
        });
    }

    fn seek(&self, sec: f64) {
        if let Some(p) = &self.player {
            p.seek(sec);
        }
    }

    fn timeline(&mut self, ui: &mut egui::Ui) {
        let width = ui.available_width();
        let (start, end) = self.region();
        let view = self.view.get_or_insert_with(|| TimelineView::new(start, f64::from(width) / (end - start).clamp(1.0, 30.0)));
        let (zoom, scroll, pointer) = ui.input(|i| (i.zoom_delta(), i.smooth_scroll_delta(), i.pointer.hover_pos()));
        if zoom != 1.0 {
            // Keeps the time under the pointer fixed.
            let x = pointer.map_or(width / 2.0, |p| p.x - ui.min_rect().left());
            let anchor = view.x_to_sec(x);
            view.pixels_per_sec = (view.pixels_per_sec * f64::from(zoom)).clamp(MIN_PIXELS_PER_SEC, MAX_PIXELS_PER_SEC);
            view.scroll_sec = anchor - f64::from(x) / view.pixels_per_sec;
        }
        view.scroll_sec = (view.scroll_sec - f64::from(scroll.x + scroll.y) / view.pixels_per_sec).max(0.0);
        let position = self.player.as_ref().map(Player::position_sec);
        if let (Some(p), Some(true)) = (position, self.player.as_ref().map(Player::is_playing)) {
            if p > view.scroll_sec + f64::from(width) / view.pixels_per_sec * 0.95 {
                view.scroll_sec = p;
            }
            ui.ctx().request_repaint();
        }
        let view = *view;

        let height = (ui.available_height() - 2.0 * ROW_H - TEMPO_H - 24.0).max(120.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        let mut spectrogram = SpectrogramView::new(&self.spectrogram, &self.style, self.args.pitch_ref.unwrap_or_default(), &self.tuning).height(height);
        if let Some(p) = position {
            spectrogram = spectrogram.playhead(p);
        }
        let output = spectrogram.show(ui, &view, &PITCH, &mut self.cache);
        if let Some(pos) = output.response.interact_pointer_pos().filter(|_| output.response.clicked()) {
            self.seek(output.geometry.x_to_sec(pos.x));
        }
        let top = output.response.rect;
        let Some(a) = &self.analysis else { return };
        let x = |sec: f64| top.left() + view.sec_to_x(sec);

        let mut clicked = None;
        let mut bottom = top.bottom();
        let beats = &a.result.beats;
        let lane = LaneHarmony::new(beats, &(0..beats.len()).collect::<Vec<_>>(), &Harmony::default());
        for (units, chords) in [(lane.chords, true), (lane.keys, false)] {
            let (rect, _) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::hover());
            bottom = rect.bottom();
            let painter = ui.painter_at(rect);
            for block in blocks(&units) {
                let (first, run) = (block.start, &units[block.clone()]);
                let cell = Rect::from_x_y_ranges(x(run[0].from)..=x(run[run.len() - 1].to), rect.y_range());
                if !cell.intersects(rect) {
                    continue;
                }
                let confidence = run.iter().map(|u| u.confidence).sum::<f32>() / run.len() as f32;
                let grey = run[0].label == NO_CHORD || confidence < self.threshold;
                let base = if grey { Color32::from_gray(70) } else { theme::DEFAULT_ACCENT };
                painter.rect_filled(cell.shrink2(vec2(0.5, 0.0)), 2.0, base.gamma_multiply(if grey { 0.4 } else { 0.15 + 0.5 * confidence }));
                let bar = Rect::from_min_size(pos2(cell.left() + 1.0, cell.bottom() - 3.0), vec2((cell.width() - 2.0) * confidence.clamp(0.0, 1.0), 2.0));
                painter.rect_filled(bar, 0.0, confidence_color(confidence));
                painter.text(cell.left_center() + vec2(4.0, 0.0), Align2::LEFT_CENTER, &run[0].label, FontId::proportional(13.0), if grey { Color32::from_gray(150) } else { theme::TEXT });
                let response = ui.interact(cell.intersect(rect), ui.scope_id().with((chords, first)), Sense::click());
                if response.clicked() {
                    clicked = Some(run[0].from);
                }
                let b = &a.result.beats[first];
                response.on_hover_ui(|ui| {
                    ui.label(format!("beat {first} at {:.2} s, confidence {confidence:.2}", run[0].from));
                    if chords {
                        for (chord, p) in b.alternatives {
                            ui.label(format!("{}  {p:.2}", chord_label(chord, b.key)));
                        }
                    }
                });
            }
        }

        let (rect, _) = ui.allocate_exact_size(vec2(width, TEMPO_H), Sense::hover());
        let painter = ui.painter_at(rect);
        let curve = &a.result.tempo_curve;
        let (low, high) = curve.iter().fold((f64::MAX, f64::MIN), |(l, h), c| (l.min(c.1), h.max(c.1)));
        let y = |bpm: f64| rect.bottom() - 6.0 - ((bpm - low) / (high - low).max(1.0)) as f32 * (TEMPO_H - 20.0);
        painter.line(curve.iter().map(|c| pos2(x(c.0), y(c.1))).collect(), Stroke::new(1.5_f32, theme::ACCENT_AMBER));
        if let Some(first) = curve.first() {
            let warning = if a.result.tempo_hint_matched { "" } else { "   ⚠ tempo hint not matched" };
            let text = format!("start {:.0} BPM, range {low:.0}..{high:.0}{warning}", first.1);
            painter.text(rect.left_top() + vec2(4.0, 2.0), Align2::LEFT_TOP, text, FontId::proportional(12.0), theme::TEXT);
        }
        bottom = bottom.max(rect.bottom());

        let painter = ui.painter_at(Rect::from_min_max(top.min, pos2(top.right(), bottom)));
        let mut lines = LineBatch::new(ui.ctx().pixels_per_point());
        for beat in &a.result.beats {
            lines.solid(x(beat.time_sec), top.top(), bottom, 1.0, Color32::from_white_alpha(35));
        }
        if self.show_onsets_only {
            for &sec in &a.onsets_only {
                lines.solid(x(sec), top.top(), bottom, 2.0, Color32::from_rgb(70, 190, 255));
            }
        }
        for d in &a.result.downbeats {
            lines.solid(x(d.time_sec), top.top(), bottom, 2.0, Color32::from_white_alpha(170));
        }
        painter.add(lines.into_shape());
        for (n, d) in a.result.downbeats.iter().enumerate() {
            let at = pos2(x(d.time_sec) + 4.0, top.top() + 2.0);
            painter.text(at, Align2::LEFT_TOP, (n + 1).to_string(), FontId::proportional(12.0), theme::TEXT);
            painter.circle_filled(at + vec2(3.0, 20.0), 3.0, confidence_color(d.confidence));
        }
        if let Some(sec) = clicked {
            self.seek(sec);
        }
    }
}

impl eframe::App for Demo {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if let Some(analysis) = self.pending.as_ref().and_then(|p| p.try_recv().ok()) {
            println!("analysed in {:.2} s", analysis.seconds);
            if self.args.print {
                print(&analysis.result);
            }
            self.analysis = Some(analysis);
            self.pending = None;
        }
        if !ctx.egui_wants_keyboard_input() && ctx.input(|i| i.key_pressed(Key::Space)) {
            if let Some(p) = &self.player {
                if p.is_playing() {
                    p.pause();
                } else {
                    p.play();
                }
            }
        }
        egui::Panel::right("options").default_size(230.0).show(ui, |ui| self.panel(ui));
        egui::CentralPanel::default().show(ui, |ui| self.timeline(ui));
        if let (Some(path), true) = (&self.args.screenshot, self.analysis.is_some()) {
            shared::screenshot_then_close(&ctx, path, &mut self.frames, 20);
        }
    }
}

fn player(audio: &DecodedAudio, region: (f64, f64)) -> Result<Player, Box<dyn std::error::Error>> {
    let player = Player::new()?;
    let audio = PreparedAudio::new(audio, player.output_rate())?;
    player.set_prepared_tracks(vec![PreparedTrack { id: 1, audio, offset_sec: 0.0, volume: 1.0, muted: false, solo: false }])?;
    player.seek(region.0);
    Ok(player)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = parse()?;
    let audio = Arc::new(decode_file(&args.audio)?);
    let params = SpectrogramParams::default();
    let spectrogram = compute_spectrogram(&audio.mono, audio.sample_rate, &params);
    let lut = Lut::builtins().iter().find(|l| l.name.eq_ignore_ascii_case(&args.lut)).cloned().unwrap_or_else(Lut::builtin);
    let style = SpectroStyle { levels: spectrogram.suggested_levels(), gamma: APP_GAMMA, lut: Arc::new(lut) };
    let start = args.region.0;
    let mut demo = Demo {
        args,
        audio,
        spectrogram,
        cache: SpectroCache::default(),
        style,
        tuning: Tuning::default(),
        view: None,
        pending: None,
        analysis: None,
        player: None,
        threshold: 0.4,
        show_onsets_only: false,
        frames: 0,
    };
    let region = (start, demo.region().1);
    demo.player = player(&demo.audio, region).inspect_err(|e| eprintln!("no playback: {e}")).ok();
    let viewport = egui::ViewportBuilder::default().with_inner_size([1400.0, 800.0]);
    eframe::run_native(
        "harmony_demo",
        eframe::NativeOptions { viewport, ..Default::default() },
        Box::new(|cc| {
            theme::install_fonts(&cc.egui_ctx);
            theme::apply(&cc.egui_ctx);
            demo.analyse(&cc.egui_ctx);
            Ok(Box::new(demo))
        }),
    )?;
    Ok(())
}
