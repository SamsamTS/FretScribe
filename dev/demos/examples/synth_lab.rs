//! Tune the synth by ear: `cargo run --release -p fretscribe-demos --example synth_lab`.
//!
//! Workflow: tune, Save (`dev/demos/soundsets/`), "Copy as Rust", paste into the default tables of
//! `crates/audio/src/sound.rs` (`DEFAULT_ARTS`, `DEFAULT_INSTRUMENTS`, `PARAMS`), commit.
//! `--screenshot out.png` saves the window and quits.

mod shared;

use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::Arc;

use eframe::egui;
use egui::{Color32, Ui};
use fretscribe_audio::sound::{Addr, Art, Change, Kind, Layer, Param, Scope, Source, PARAMS, STRINGS, TOP_FRET};
use fretscribe_audio::{wav, DecodedAudio, Player, PreparedAudio, PreparedTrack, SoundSet};
use fretscribe_demos::lab::{self, Audition, Figure, Levels, Variant, TUNINGS};

const EXTENSION: &str = "soundset.json";
/// Sample rate of the offline renders (levels, scope, export).
const RATE: u32 = 48_000;

#[derive(Clone, Default)]
struct Slot {
    set: SoundSet,
    saved: SoundSet,
    path: Option<PathBuf>,
}

struct Lab {
    slots: [Slot; 2],
    active: usize,
    /// What the player and the level thread were last given.
    heard: SoundSet,
    recent: Vec<PathBuf>,
    /// The instrument the player plays.
    instrument: String,
    inst: usize,
    audition: Audition,
    velocity: u8,
    override_velocity: bool,
    high: bool,
    art: Art,
    /// Articulation edits go to every instrument.
    shared_art: bool,
    clipboard: Option<Change>,
    paste_target: (usize, Art),
    player: Result<Player, String>,
    looping: bool,
    /// The figure playing, to rebuild its notes when the set changes.
    playing: bool,
    message: String,
    issues: Vec<String>,
    show_changes: bool,
    scope: Vec<f32>,
    spectrum: Vec<f32>,
    peak: f32,
    levels: Option<Levels>,
    jobs: mpsc::Sender<(SoundSet, String, Audition)>,
    results: mpsc::Receiver<Levels>,
    measured: Option<(SoundSet, usize, String)>,
    shot: Option<PathBuf>,
    frames: u32,
}

fn state_path() -> PathBuf {
    std::env::temp_dir().join("fretscribe_synth_lab.json")
}

/// The worker computes only the latest request.
fn level_thread(ctx: egui::Context) -> (mpsc::Sender<(SoundSet, String, Audition)>, mpsc::Receiver<Levels>) {
    let (jobs, rx) = mpsc::channel::<(SoundSet, String, Audition)>();
    let (tx, results) = mpsc::channel();
    std::thread::spawn(move || {
        while let Ok(mut job) = rx.recv() {
            while let Ok(newer) = rx.try_recv() {
                job = newer;
            }
            if tx.send(lab::levels(&job.0, &job.1, &job.2, RATE)).is_err() {
                return;
            }
            ctx.request_repaint();
        }
    });
    (jobs, results)
}

impl Lab {
    fn new(ctx: &egui::Context, shot: Option<PathBuf>) -> Self {
        let (jobs, results) = level_thread(ctx.clone());
        let mut lab = Self {
            slots: Default::default(),
            active: 0,
            heard: SoundSet::default(),
            recent: Vec::new(),
            instrument: String::new(),
            inst: 0,
            audition: Audition { figure: Figure::Normal, variant: Variant::Single, tuning: 0, string: 0, fret: 5, velocity: None },
            velocity: 100,
            override_velocity: false,
            high: false,
            art: Art::Normal,
            shared_art: false,
            clipboard: None,
            paste_target: (0, Art::Normal),
            player: Player::new().map_err(|e| e.to_string()),
            looping: false,
            playing: false,
            message: String::new(),
            issues: Vec::new(),
            show_changes: false,
            scope: Vec::new(),
            spectrum: Vec::new(),
            peak: 0.0,
            levels: None,
            jobs,
            results,
            measured: None,
            shot,
            frames: 0,
        };
        lab.restore();
        lab
    }

    fn slot(&mut self) -> &mut Slot {
        &mut self.slots[self.active]
    }

    fn set(&self) -> &SoundSet {
        &self.slots[self.active].set
    }

    fn name(&self) -> String {
        self.set().instruments[self.inst].name.clone()
    }

    fn restore(&mut self) {
        let Some(state) = std::fs::read_to_string(state_path()).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) else { return };
        let number = |k: &str| state[k].as_u64().unwrap_or(0) as usize;
        self.recent = state["recent"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(PathBuf::from)).collect();
        for (i, key) in ["a", "b"].into_iter().enumerate() {
            if let Some(path) = state[key].as_str() {
                self.active = i;
                self.open(PathBuf::from(path));
            }
        }
        self.active = number("active").min(1);
        self.inst = number("instrument").min(self.set().instruments.len() - 1);
        self.audition.tuning = number("tuning").min(TUNINGS.len() - 1);
        self.audition.string = number("string").min(STRINGS - 1) as u8;
    }

    fn remember(&self) {
        let path = |i: usize| self.slots[i].path.clone();
        let state = serde_json::json!({
            "a": path(0), "b": path(1), "active": self.active, "instrument": self.inst,
            "tuning": self.audition.tuning, "string": self.audition.string, "recent": self.recent,
        });
        if let Err(e) = std::fs::write(state_path(), state.to_string()) {
            eprintln!("{e}");
        }
    }

    fn add_recent(&mut self, path: PathBuf) {
        self.recent.retain(|p| *p != path);
        self.recent.insert(0, path);
        self.recent.truncate(10);
    }

    fn open(&mut self, path: PathBuf) {
        match lab::load(&path) {
            Ok((set, issues)) => {
                let set = Arc::unwrap_or_clone(set);
                *self.slot() = Slot { saved: set.clone(), set, path: Some(path.clone()) };
                self.issues = issues;
                self.inst = 0;
                self.add_recent(path);
            }
            Err(e) => self.message = format!("{}: {e}", path.display()),
        }
    }

    fn save(&mut self, pick: bool) {
        let dialog =
            || rfd::FileDialog::new().add_filter("Sound set", &["json"]).set_file_name(format!("sound.{EXTENSION}")).set_directory(concat!(env!("CARGO_MANIFEST_DIR"), "/soundsets")).save_file();
        let Some(path) = self.slot().path.clone().filter(|_| !pick).or_else(dialog) else { return };
        let text = self.set().to_json();
        match std::fs::write(&path, text + "\n") {
            Ok(()) => {
                let slot = self.slot();
                (slot.saved, slot.path) = (slot.set.clone(), Some(path.clone()));
                self.message = format!("Saved {}", path.display());
                self.add_recent(path);
            }
            Err(e) => self.message = e.to_string(),
        }
    }

    fn files(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui.button("New").clicked() {
                *self.slot() = Slot::default();
                self.inst = 0;
            }
            if ui.button("Open…").clicked() {
                let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/soundsets");
                if let Some(path) = rfd::FileDialog::new().add_filter("Sound set", &["json"]).set_directory(dir).pick_file() {
                    self.open(path);
                }
            }
            if ui.button("Save").clicked() {
                self.save(false);
            }
            if ui.button("Save as…").clicked() {
                self.save(true);
            }
            if ui.button("Revert").clicked() {
                let slot = self.slot();
                slot.set = slot.saved.clone();
            }
            let recent = self.recent.clone();
            ui.menu_button("Recent", |ui| {
                for path in recent {
                    if ui.button(path.display().to_string()).clicked() {
                        self.open(path);
                        ui.close();
                    }
                }
            });
            ui.separator();
            for (i, name) in ["A", "B"].into_iter().enumerate() {
                if ui.selectable_label(self.active == i, name).clicked() {
                    self.active = i;
                }
            }
            if ui.button("Swap").clicked() {
                self.slots.swap(0, 1);
            }
            if ui.button("Copy A to B").clicked() {
                self.slots[1].set = self.slots[0].set.clone();
            }
            ui.separator();
            ui.toggle_value(&mut self.show_changes, "Changed from default");
            if ui.button("Copy as Rust").clicked() {
                ui.ctx().copy_text(lab::rust_export(self.set()));
                self.message = "Rust code copied".to_owned();
            }
            let slot = &mut self.slots[self.active];
            let file = slot.path.as_ref().and_then(|p| p.file_name()).map_or("(unsaved)".into(), |n| n.to_string_lossy().into_owned());
            ui.label(format!("{file}{}", if slot.set == slot.saved { "" } else { " *" }));
            ui.add(egui::TextEdit::singleline(&mut slot.set.name).hint_text("name").desired_width(100.0));
            ui.add(egui::TextEdit::singleline(&mut slot.set.note).hint_text("note").desired_width(200.0));
        });
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
        if !self.issues.is_empty() {
            ui.horizontal(|ui| {
                ui.colored_label(Color32::YELLOW, format!("{} problem(s) in the file", self.issues.len()));
                if ui.button("Dismiss").clicked() {
                    self.issues.clear();
                }
            });
            egui::ScrollArea::vertical().id_salt("issues").max_height(80.0).show(ui, |ui| {
                for issue in &self.issues {
                    ui.label(issue);
                }
            });
        }
    }

    fn source_label(&self, source: Source, own: Addr) -> String {
        match source {
            Source::Default => "default".to_owned(),
            Source::Shared if own.inst.is_none() => "own".to_owned(),
            Source::Shared => "from every instrument".to_owned(),
            Source::At(i, layer) if Some(i) == own.inst && layer == own.layer => "own".to_owned(),
            Source::At(i, layer) => format!("from {} / {}", self.set().instruments[i].name, lab::layer_label(layer)),
        }
    }

    /// One parameter at one address; `base` is the tone an articulation changes.
    fn row(&mut self, ui: &mut Ui, addr: Addr, base: f32) {
        let p: &Param = &PARAMS[addr.param];
        let own = self.set().get(addr);
        let art = match addr.layer {
            Layer::Art(art) => Some(art),
            _ => None,
        };
        let (current, source) = match art {
            Some(art) => match self.set().change(addr.inst, art, addr.param) {
                Some((c, s)) => (Some(c), Some(s)),
                None => (None, None),
            },
            None => {
                let (v, s) = self.set().value(addr);
                (Some(Change::Set(v)), Some(s))
            }
        };
        let mut new = None;
        let mut clear = false;
        ui.horizontal(|ui| {
            let label = ui.add_sized([170.0, 18.0], egui::Label::new(format!("{}{}", if own.is_some() { "● " } else { "" }, p.label)).truncate().sense(egui::Sense::click()));
            label.context_menu(|ui| {
                if ui.button("Copy").clicked() {
                    self.clipboard = current;
                    ui.close();
                }
                if ui.add_enabled(self.clipboard.is_some(), egui::Button::new("Paste")).clicked() {
                    new = self.clipboard;
                    ui.close();
                }
            });
            // `unit` is the parameter's, or "" for a factor.
            let slider = |ui: &mut Ui, v: &mut f64, min: f64, max: f64, log: bool, unit: &str| {
                ui.add(egui::Slider::new(v, min..=max).logarithmic(log).clamping(egui::SliderClamping::Never).suffix(format!(" {unit}"))).changed()
            };
            match current {
                Some(change) if art.is_some() => {
                    let mut kind = change.kind();
                    egui::ComboBox::from_id_salt(("kind", addr.param)).width(50.0).selected_text(format!("{kind:?}")).show_ui(ui, |ui| {
                        for k in [Kind::Mul, Kind::Add, Kind::Set, Kind::Mix] {
                            ui.selectable_value(&mut kind, k, format!("{k:?}"));
                        }
                    });
                    if kind != change.kind() {
                        new = Some(Change::neutral(kind, f64::from(base)));
                    }
                    match change {
                        Change::Mul(mut v) => {
                            if slider(ui, &mut v, 0.0, 4.0, false, "") {
                                new = Some(Change::Mul(v));
                            }
                        }
                        Change::Add(mut v) => {
                            let span = p.max - p.min;
                            if slider(ui, &mut v, -span, span, false, p.unit) {
                                new = Some(Change::Add(v));
                            }
                        }
                        Change::Set(mut v) => {
                            if slider(ui, &mut v, p.min, p.max, p.log, p.unit) {
                                new = Some(Change::Set(v));
                            }
                        }
                        Change::Mix { mut to, mut amount } => {
                            if slider(ui, &mut to, p.min, p.max, p.log, p.unit) | ui.add(egui::Slider::new(&mut amount, 0.0..=1.0).text("by")).changed() {
                                new = Some(Change::Mix { to, amount });
                            }
                        }
                    }
                    ui.label(format!("= {:.4}", p.clamp(f64::from(change.apply(base)))));
                }
                Some(Change::Set(mut v)) => {
                    if slider(ui, &mut v, p.min, p.max, p.log, p.unit) {
                        new = Some(Change::Set(v));
                    }
                }
                _ => {
                    ui.label(format!("{base:.4}"));
                    if ui.small_button("+ change").clicked() {
                        new = Some(Change::neutral(p.change, f64::from(base)));
                    }
                }
            }
            if let Some(source) = source {
                ui.weak(self.source_label(source, addr));
            }
            clear = own.is_some() && ui.small_button("×").on_hover_text("Clear the override").clicked();
        });
        if clear {
            self.slot().set.set(addr, None);
        } else if let Some(change) = new {
            self.slot().set.set(addr, Some(change));
        }
    }

    fn rows(&mut self, ui: &mut Ui, inst: Option<usize>, layer: Layer, scope: Scope) {
        // The tone an articulation is applied to: the selected string and fret.
        let heard = self.set().resolve().instruments[self.inst].tone(self.audition.string, self.audition.fret, []);
        for param in (0..PARAMS.len()).filter(|&p| PARAMS[p].scope == scope) {
            let base = heard.get(param).copied().unwrap_or(0.0);
            self.row(ui, Addr { inst, layer, param }, base);
        }
    }

    fn instruments(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for i in 0..self.set().instruments.len() {
                let name = self.set().instruments[i].name.clone();
                if ui.selectable_label(self.inst == i, name).clicked() {
                    self.inst = i;
                }
            }
        });
        let i = self.inst;
        let names: Vec<String> = self.set().instruments.iter().map(|x| x.name.clone()).collect();
        ui.horizontal_wrapped(|ui| {
            let id = ui.scope_id().with("rename");
            let mut name = ui.data_mut(|d| d.get_temp::<(usize, String)>(id)).filter(|n| n.0 == i).map_or_else(|| names[i].clone(), |n| n.1);
            let edit = ui.add(egui::TextEdit::singleline(&mut name).desired_width(120.0));
            if edit.lost_focus() {
                lab::rename(&mut self.slot().set, i, &name);
            }
            // Asked before `data_mut`: both lock the context.
            let focused = edit.has_focus();
            ui.data_mut(|d| {
                if focused {
                    d.insert_temp(id, (i, name));
                } else {
                    d.remove::<(usize, String)>(id);
                }
            });
            let parent = self.set().instruments[i].parent.clone();
            let mut chosen = parent.clone();
            egui::ComboBox::from_id_salt("parent").selected_text(parent.as_deref().map_or("no parent".to_owned(), |p| format!("parent: {p}"))).show_ui(ui, |ui| {
                ui.selectable_value(&mut chosen, None, "no parent");
                for (j, other) in names.iter().enumerate() {
                    // Never a cycle: not itself nor one of its descendants.
                    if !self.set().chain(j).contains(&i) {
                        ui.selectable_value(&mut chosen, Some(other.clone()), other);
                    }
                }
            });
            if chosen != parent {
                self.slot().set.instruments[i].parent = chosen;
            }
            if ui.button("Duplicate").clicked() {
                self.inst = lab::duplicate(&mut self.slot().set, i, false);
            }
            if ui.button("Derive").clicked() {
                self.inst = lab::duplicate(&mut self.slot().set, i, true);
            }
            if ui.button("Delete").clicked() {
                lab::delete(&mut self.slot().set, i);
            }
            if ui.button("◀").clicked() && i > 0 {
                self.slot().set.instruments.swap(i, i - 1);
                self.inst = i - 1;
            }
            if ui.button("▶").clicked() && i + 1 < names.len() {
                self.slot().set.instruments.swap(i, i + 1);
                self.inst = i + 1;
            }
        });
        self.inst = self.inst.min(self.set().instruments.len() - 1);
    }

    fn model(&mut self, ui: &mut Ui) {
        self.instruments(ui);
        ui.separator();
        egui::ScrollArea::vertical().id_salt("model").auto_shrink(false).show(ui, |ui| {
            let i = self.inst;
            ui.collapsing("Tone, all strings", |ui| self.rows(ui, Some(i), Layer::Base, Scope::Tone));
            let s = self.audition.string;
            ui.collapsing(format!("String {} (from the lowest)", s + 1), |ui| {
                let layer = if self.high { Layer::High(s) } else { Layer::Low(s) };
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.high, false, "low (open)");
                    ui.selectable_value(&mut self.high, true, format!("high (fret {TOP_FRET})"));
                    ui.add(egui::Slider::new(&mut self.audition.fret, 0..=TOP_FRET).text("preview fret"));
                });
                ui.horizontal(|ui| {
                    if ui.button("Copy both sets to the other strings").clicked() {
                        for to in (0..STRINGS as u8).filter(|&to| to != s) {
                            lab::copy_layer(&mut self.slot().set, (i, Layer::Low(s)), (i, Layer::Low(to)));
                            lab::copy_layer(&mut self.slot().set, (i, Layer::High(s)), (i, Layer::High(to)));
                        }
                    }
                    if ui.button("Low onto high").clicked() {
                        lab::copy_layer(&mut self.slot().set, (i, Layer::Low(s)), (i, Layer::High(s)));
                    }
                });
                self.rows(ui, Some(i), layer, Scope::Tone);
                let tone = self.set().resolve().instruments[i].tone(s, self.audition.fret, []);
                let preview: Vec<String> = PARAMS.iter().zip(tone).map(|(p, v)| format!("{} {v:.3}", p.id)).collect();
                ui.weak(format!("At fret {}: {}", self.audition.fret, preview.join(", ")));
            });
            ui.collapsing("Articulations", |ui| self.articulations(ui));
            ui.collapsing("Amp", |ui| self.rows(ui, Some(i), Layer::Base, Scope::Amp));
            ui.collapsing("Performance (global)", |ui| self.rows(ui, None, Layer::Base, Scope::Perform));
        });
    }

    fn articulations(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for &art in Art::ALL {
                let marked = (0..PARAMS.len()).any(|p| self.set().change(Some(self.inst), art, p).is_some());
                if ui.selectable_label(self.art == art, format!("{}{}", art.label(), if marked { " •" } else { "" })).clicked() {
                    self.art = art;
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("Edit for:");
            ui.selectable_value(&mut self.shared_art, false, "this instrument");
            ui.selectable_value(&mut self.shared_art, true, "every instrument");
        });
        ui.horizontal(|ui| {
            ui.label("Copy onto:");
            let names: Vec<String> = self.set().instruments.iter().map(|x| x.name.clone()).collect();
            self.paste_target.0 = self.paste_target.0.min(names.len() - 1);
            egui::ComboBox::from_id_salt("target_inst").selected_text(&names[self.paste_target.0]).show_ui(ui, |ui| {
                for (j, name) in names.iter().enumerate() {
                    ui.selectable_value(&mut self.paste_target.0, j, name);
                }
            });
            egui::ComboBox::from_id_salt("target_art").selected_text(self.paste_target.1.label()).show_ui(ui, |ui| {
                for &art in Art::ALL {
                    ui.selectable_value(&mut self.paste_target.1, art, art.label());
                }
            });
            if ui.button("Copy").clicked() {
                let (from, to) = ((self.inst, Layer::Art(self.art)), (self.paste_target.0, Layer::Art(self.paste_target.1)));
                lab::copy_layer(&mut self.slot().set, from, to);
            }
        });
        let inst = (!self.shared_art).then_some(self.inst);
        self.rows(ui, inst, Layer::Art(self.art), Scope::Tone);
    }

    fn play(&mut self) {
        let (notes, seconds) = lab::played(self.set(), &self.audition);
        let audio = lab::render(self.set(), &self.name(), &self.audition, RATE);
        self.peak = audio.iter().fold(0.0, |m, s| m.max(s.abs()));
        let start = audio.iter().position(|s| *s != 0.0).unwrap_or(0);
        self.scope = audio[start..audio.len().min(start + RATE as usize / 20)].to_vec();
        self.spectrum = lab::spectrum(&self.scope, RATE, 200);
        let name = self.name();
        let Ok(player) = &self.player else { return };
        let rate = player.output_rate();
        // A silent track gives the transport its length.
        let silence = DecodedAudio::from_interleaved(rate, 1, vec![0.0; (seconds * f64::from(rate)) as usize]).and_then(|a| PreparedAudio::new(&a, rate));
        let tracks = silence.and_then(|audio| player.set_prepared_tracks(vec![PreparedTrack { id: 1, audio, offset_sec: 0.0, volume: 1.0, muted: false, solo: false }]));
        if let Err(e) = tracks {
            self.message = e.to_string();
            return;
        }
        // No stop first: it would swallow the seek of a figure that is still playing.
        player.set_region(Some((0.0, seconds)));
        player.set_loop(self.looping);
        player.set_instrument(&name);
        player.set_performance(notes, 1.0);
        player.seek(0.0);
        player.play();
        self.playing = true;
    }

    fn audition_panel(&mut self, ui: &mut Ui) {
        let open = TUNINGS[self.audition.tuning].1;
        self.audition.string = self.audition.string.min(open.len() as u8 - 1);
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("tuning").selected_text(TUNINGS[self.audition.tuning].0).show_ui(ui, |ui| {
                for (i, t) in TUNINGS.iter().enumerate() {
                    ui.selectable_value(&mut self.audition.tuning, i, t.0);
                }
            });
            ui.label("String");
            for s in 0..open.len() as u8 {
                ui.selectable_value(&mut self.audition.string, s, format!("{}", s + 1));
            }
            ui.add(egui::Slider::new(&mut self.audition.fret, 0..=TOP_FRET - 3).text("fret"));
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.override_velocity, "velocity");
            ui.add_enabled(self.override_velocity, egui::Slider::new(&mut self.velocity, 1..=127));
            self.audition.velocity = self.override_velocity.then_some(self.velocity);
            for (v, name) in [(Variant::Single, "single"), (Variant::Chord, "chord"), (Variant::Phrase, "phrase")] {
                ui.selectable_value(&mut self.audition.variant, v, name);
            }
            if ui.checkbox(&mut self.looping, "loop").changed() {
                if let Ok(p) = &self.player {
                    p.set_loop(self.looping);
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            for &(figure, name) in Figure::ALL {
                if ui.add(egui::Button::new(name).min_size([100.0, 32.0].into()).selected(self.audition.figure == figure)).clicked() {
                    self.audition.figure = figure;
                    if self.audition.variant == Variant::Sweep {
                        self.audition.variant = Variant::Single;
                    }
                    self.play();
                }
            }
        });
        ui.horizontal(|ui| {
            if ui.button("Sweep the frets").clicked() {
                self.audition.variant = Variant::Sweep;
                self.play();
            }
            if ui.button("Stop").clicked() {
                if let Ok(p) = &self.player {
                    p.stop();
                }
                self.playing = false;
            }
            if ui.button("Export WAV…").clicked() {
                if let Some(path) = rfd::FileDialog::new().add_filter("WAV", &["wav"]).set_file_name("audition.wav").save_file() {
                    let audio = lab::render(self.set(), &self.name(), &self.audition, RATE);
                    self.message = std::fs::write(&path, wav::encode_mono_f32(RATE, &audio)).map_or_else(|e| e.to_string(), |()| format!("Wrote {}", path.display()));
                }
            }
            match &self.player {
                Err(e) => drop(ui.colored_label(Color32::RED, format!("No audio: {e}"))),
                Ok(_) if self.peak > 1.0 => drop(ui.colored_label(Color32::RED, format!("CLIPS: peak {:.2}", self.peak))),
                Ok(_) => drop(ui.weak("Space repeats the last figure")),
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().id_salt("feedback").auto_shrink(false).show(ui, |ui| {
            ui.label("First 50 ms of the last figure, and its spectrum (40 Hz to 16 kHz, -90 to 0 dB)");
            plot(ui, &self.scope, -1.0, 1.0);
            plot(ui, &self.spectrum, -90.0, 0.0);
            let Some(levels) = &self.levels else { return };
            let table = |ui: &mut Ui, id: &str, rows: &mut dyn Iterator<Item = (String, [f32; 4])>| {
                egui::Grid::new(id).striped(true).show(ui, |ui| {
                    for head in ["dB", "attack RMS", "attack peak", "body RMS", "body peak"] {
                        ui.strong(head);
                    }
                    ui.end_row();
                    for (name, values) in rows {
                        ui.label(name);
                        for v in values {
                            ui.label(format!("{v:+.1}"));
                        }
                        ui.end_row();
                    }
                });
            };
            table(ui, "figures", &mut levels.figures.iter().map(|f| (f.0.to_owned(), f.1)));
            ui.separator();
            table(ui, "strings", &mut levels.strings.iter().enumerate().map(|(i, &l)| (format!("string {}", i + 1), l)));
        });
    }

    fn changes(&mut self, ctx: &egui::Context) {
        let mut open = self.show_changes;
        egui::Window::new("Changed from default").open(&mut open).vscroll(true).show(ctx, |ui| {
            let differences = lab::differences(self.set());
            if differences.is_empty() {
                ui.label("Nothing: this is the default sound.");
            }
            egui::Grid::new("changes").striped(true).show(ui, |ui| {
                for d in differences {
                    ui.label(d.instrument.as_deref().unwrap_or("every instrument"));
                    ui.label(lab::layer_label(d.addr.layer));
                    ui.label(PARAMS[d.addr.param].label);
                    ui.label(lab::change_label(d.now));
                    ui.weak(format!("default {}", lab::change_label(d.was)));
                    ui.end_row();
                }
            });
        });
        self.show_changes = open;
    }

    /// Hands a changed set to the player and the level thread.
    fn sync(&mut self) {
        let set = &self.slots[self.active].set;
        self.inst = self.inst.min(set.instruments.len() - 1);
        if *set != self.heard {
            self.heard = set.clone();
            if let Ok(player) = &self.player {
                player.set_sound_set(Arc::new(set.clone()));
                // Performance rules apply from the next note.
                if self.playing {
                    player.set_performance(lab::played(set, &self.audition).0, 1.0);
                }
            }
        }
        let name = self.heard.instruments[self.inst].name.clone();
        let key = (self.inst, format!("{:?}", self.audition));
        if self.measured.as_ref().is_none_or(|m| m.0 != self.heard || (m.1, &m.2) != (key.0, &key.1)) {
            self.measured = Some((self.heard.clone(), key.0, key.1));
            // A closed channel only means no more levels.
            drop(self.jobs.send((self.heard.clone(), name.clone(), self.audition.clone())));
        }
        if name != self.instrument {
            if let Ok(player) = &self.player {
                player.set_instrument(&name);
            }
            self.instrument = name;
        }
        while let Ok(levels) = self.results.try_recv() {
            self.levels = Some(levels);
        }
    }
}

fn plot(ui: &mut Ui, values: &[f32], lo: f32, hi: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 90.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 2.0, Color32::from_black_alpha(80));
    let n = values.len().max(2) - 1;
    let points = values.iter().enumerate().map(|(i, v)| egui::pos2(rect.left() + rect.width() * i as f32 / n as f32, rect.bottom() - rect.height() * ((v - lo) / (hi - lo)).clamp(0.0, 1.0)));
    ui.painter().line(points.collect(), egui::Stroke::new(1.0, Color32::LIGHT_GREEN));
}

impl eframe::App for Lab {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if ctx.memory(|m| m.focused().is_none()) && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Space)) {
            self.play();
        }
        egui::Panel::top("files").show(ui, |ui| self.files(ui));
        egui::Panel::left("model").default_size(640.0).resizable(true).show(ui, |ui| self.model(ui));
        egui::CentralPanel::default().show(ui, |ui| self.audition_panel(ui));
        self.changes(&ctx);
        self.sync();
        if let Some(path) = &self.shot {
            shared::screenshot_then_close(&ctx, path, &mut self.frames, 20);
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.remember();
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    let shot: Option<PathBuf> = args.iter().position(|a| a == "--screenshot").and_then(|i| args.get(i + 1)).map(Into::into);
    eframe::run_native(
        "FretScribe synth lab",
        eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size([1400.0, 900.0]), ..Default::default() },
        Box::new(|cc| {
            fretscribe_ui::theme::install_fonts(&cc.egui_ctx);
            fretscribe_ui::theme::apply(&cc.egui_ctx);
            let mut lab = Lab::new(&cc.egui_ctx, shot);
            if lab.shot.is_some() {
                lab.play();
            }
            Ok(Box::new(lab))
        }),
    )
}
