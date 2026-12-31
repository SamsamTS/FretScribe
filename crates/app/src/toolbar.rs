//! The top toolbar of the editor screen: the controls of its groups (`frame` lays them out).

use eframe::egui::{self, Ui};
use fretscribe_analysis::{clamp_gamma, Levels, GAMMA_DEFAULT, GAMMA_MAX, GAMMA_MIN, MIN_LEVELS_GAP};
use fretscribe_audio::SynthPreset;
use fretscribe_core::{division_name, NotePolicy, Tuning, UndoStack, STRAIGHT_DIVISIONS, TRIPLET_DIVISIONS};
use fretscribe_ui::kit::{self, dropdown, hint, ibtn, sep, text_field, Dd, Field, FieldOpts, Scale};
use fretscribe_ui::theme;
use fretscribe_ui::toolbar_layout::Group;

use crate::form::{normalise_tuning, parse_tempo, parse_tuning, preset_texts, time_sig_choice, time_sig_text, tuning_text, Instrument, AUTO, MAX_CAPO, SIGNATURES};
use crate::session::Session;
use crate::Request;
use fretscribe_analysis::harmony::{TEMPO_PLACEHOLDER, TEMPO_TIP};
use fretscribe_ui::kit::Tip as _;

const FOCUS_TIP: &str = "Emphasises the guitar's frequency range in the mix, based on the tuning, capo and reference pitch. It does not separate instruments.";
const LEVELS_TIP: &str = "Levels: everything below the left handle is black, everything above the right handle is the brightest colour";
const Q_TIP: &str = "Spectrogram quality factor: higher resolves pitch better, lower resolves time better (recomputes the spectrograms)";
const GAMMA_TIP: &str = "Gamma: lower it to make only the strongest values stand out, raise it to bring out the weakest ones";

mod frame;

/// Whether the Grid group sits on the left side of its row (set by `frame` each frame): then its edit-measures button is
/// the first control, else the last, so that it does not move when toggling the mode (the group grows away from it).
fn grid_left(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(kit::uid("grid_left"))).unwrap_or(false)
}

pub fn show(ui: &mut Ui, s: &mut Session) -> Vec<Request> {
    let ctx = &ui.ctx().clone();
    let mut requests = Vec::new();
    // No border: the panel's own separator line is the only edge, at the bottom.
    let style = egui::Frame::new().fill(theme::WINDOW_BG).inner_margin(egui::Margin::symmetric(0, kit::GROUP_MARGIN as i8));
    let bar = egui::Panel::top("toolbar").frame(style).show(ui, |ui| frame::show(ui, s, &mut requests));
    kit::set_toast_top(ui.ctx(), bar.response.rect.bottom());
    if s.ui.spectro_q != s.q_applied && !ctx.input(|i| i.pointer.any_down()) {
        s.q_changed();
    }
    requests
}

/// A group's controls, the same inline and in its dropdown.
fn controls(ui: &mut Ui, s: &mut Session, group: Group, requests: &mut Vec<Request>) {
    match group {
        Group::Project => project(ui, requests),
        Group::History => history(ui, s),
        Group::Tuning => tuning(ui, s),
        Group::Spectrogram => display(ui, s),
        Group::Playback => {
            transport(ui, s);
            sep(ui);
            speed(ui, s);
        }
        Group::Listening => listening(ui, s),
        Group::Grid => grid(ui, s),
    }
}

/// A piece of a collapsed group's button.
enum Part {
    Icon(&'static str, f32),
    /// An icon that shows whether it is on.
    Toggle(&'static str, f32, bool),
    /// The text shown, and the others the button is sized for so that it does not change width.
    Text(String, Vec<String>),
    Sep,
}

/// What the button of a collapsed group shows.
fn chip(s: &Session, group: Group, left: bool) -> Vec<Part> {
    let icon = |name| Part::Icon(name, 18.0);
    match group {
        Group::Tuning => {
            let names = preset_texts(instrument(&s.project.tuning)).iter().map(|p| p.0.to_owned()).collect();
            vec![icon("tuning"), Part::Text(s.project.tuning.name.clone(), names), icon("capo"), Part::Text(s.project.capo.to_string(), vec![MAX_CAPO.to_string()])]
        }
        Group::Spectrogram => {
            let names = s.luts.names();
            vec![icon("string-colors"), Part::Text(names[s.luts.index_of(&s.prefs().lut_name)].clone(), names.to_vec())]
        }
        Group::Listening => {
            let state = if s.ui.synth_on || s.ui.synth_solo { "On" } else { "Off" };
            let volume = format!("{:.0}%", s.ui.synth_volume * 100.0);
            vec![icon("synth"), Part::Text(state.to_owned(), vec!["Off".to_owned()]), Part::Sep, Part::Text(volume, vec!["100%".to_owned()]), Part::Sep, Part::Toggle("solo", 18.0, s.ui.synth_solo)]
        }
        Group::Grid => {
            let samples = |options: &[u8]| options.iter().map(|d| division_text(Some(*d))).chain([division_text(None)]).collect();
            let edit = Part::Toggle("edit-measures", 18.0, s.edit_measures);
            let mut parts = vec![
                icon("grid"),
                Part::Text(division_text(s.ui.snap_grid.straight()), samples(&STRAIGHT_DIVISIONS)),
                Part::Sep,
                Part::Text(division_text(s.ui.snap_grid.triplet()), samples(&TRIPLET_DIVISIONS)),
            ];
            if left {
                parts.splice(0..0, [edit, Part::Sep]);
            } else {
                parts.extend([Part::Sep, edit]);
            }
            parts
        }
        Group::Project | Group::History | Group::Playback => Vec::new(),
    }
}

/// What the wheel and right-click do on the button of a collapsed group, for its tooltip.
fn chip_hint(group: Group) -> &'static str {
    match group {
        Group::Spectrogram => "\nScroll: colour map",
        Group::Listening => "\nScroll: synth volume. Right-click: synth on / off (right of the last line: synth solo)",
        Group::Grid => "\nScroll: division. Right-click: none / back (straight left of the line, triplet right of it); on the pencil: edit measures on / off",
        Group::Project | Group::History | Group::Tuning | Group::Playback => "",
    }
}

/// The wheel and right-click on the button of a collapsed group; `right` is the side of its separator.
fn chip_input(ui: &mut Ui, s: &mut Session, group: Group, r: &egui::Response, segment: usize) {
    match group {
        Group::Spectrogram => {
            let current = s.luts.index_of(&s.prefs().lut_name);
            if let Some(i) = kit::wheel_pick(ui, r, current, s.luts.names().len()) {
                s.prefs_mut().lut_name = s.luts.names()[i].clone();
                s.display_changed();
            }
        }
        Group::Listening => {
            let before = (s.ui.synth_on, s.ui.synth_volume);
            kit::wheel_value(ui, r, &mut s.ui.synth_volume, &(0.0..=1.0), 0.05, false);
            if segment >= 2 {
                if r.secondary_clicked() {
                    s.set_synth_solo(!s.ui.synth_solo);
                }
            } else {
                s.ui.synth_on ^= r.secondary_clicked() && !s.ui.synth_solo;
            }
            if before != (s.ui.synth_on, s.ui.synth_volume) {
                s.player_resync(false);
            }
        }
        Group::Grid => {
            // Segments, split by the separators: the edit button, then the straight and the triplet division.
            let left = grid_left(ui.ctx());
            let part = if left { segment.checked_sub(1) } else { (segment < 2).then_some(segment) };
            match part {
                None => s.edit_measures ^= r.secondary_clicked(),
                Some(triplet) => {
                    let (choices, selected) = divisions(s, triplet > 0);
                    let picked = kit::wheel_pick(ui, r, selected, choices.len());
                    set_division(ui, s, triplet > 0, r, picked);
                }
            }
        }
        Group::Project | Group::History | Group::Tuning | Group::Playback => {}
    }
}

/// The straight or triplet choices (none first) and the index of the current one.
fn divisions(s: &Session, triplet: bool) -> (Vec<Option<u8>>, usize) {
    let (options, current) = if triplet { (&TRIPLET_DIVISIONS[..], s.ui.snap_grid.triplet()) } else { (&STRAIGHT_DIVISIONS[..], s.ui.snap_grid.straight()) };
    let choices: Vec<Option<u8>> = std::iter::once(None).chain(options.iter().copied().map(Some)).collect();
    let selected = choices.iter().position(|c| *c == current).unwrap_or(0);
    (choices, selected)
}

/// Applies the choice `picked`, or the right-click on `r`: to none, or back from it.
fn set_division(ui: &Ui, s: &mut Session, triplet: bool, r: &egui::Response, picked: Option<usize>) {
    let (choices, selected) = divisions(s, triplet);
    let current = choices[selected];
    let memory = fretscribe_ui::kit::uid(("previous_division", triplet));
    let division = match picked {
        Some(i) => choices[i],
        None if !r.secondary_clicked() => return,
        None if current.is_some() => {
            ui.data_mut(|d| d.insert_temp(memory, current));
            None
        }
        None => ui.data(|d| d.get_temp::<Option<u8>>(memory)).flatten().or(choices[1]),
    };
    s.ui.snap_grid = s.ui.snap_grid.with(triplet, division);
}

fn division_text(division: Option<u8>) -> String {
    division.map_or("None", division_name).to_owned()
}

fn instrument(tuning: &Tuning) -> Instrument {
    if tuning.open_strings.first().is_some_and(|m| *m < 34) {
        Instrument::Bass
    } else {
        Instrument::Guitar
    }
}

fn project(ui: &mut Ui, requests: &mut Vec<Request>) {
    let mut push = |ui: &mut Ui, icon, request, tip| {
        if ibtn(ui, icon, tip, false).clicked() {
            requests.push(request);
        }
    };
    ui.add_enabled_ui(false, |ui| ibtn(ui, "settings", "Settings (not available yet)", false));
    sep(ui);
    push(ui, "save", Request::Save, "Save (Ctrl+S)");
    push(ui, "save-as", Request::SaveAs, "Save under a new name (Ctrl+Shift+S)");
    push(ui, "import", Request::ImportPick, "Import\u{2026} (MusicXML, Guitar Pro 3-5)");
    push(ui, "export", Request::ExportForm, "Export… (MusicXML, Guitar Pro)");
}

fn history(ui: &mut Ui, s: &mut Session) {
    let mut steps = None;
    for (redo, icon, name, verb, keys) in [(false, "undo", "Undo", "undo", "Ctrl+Z"), (true, "redo", "Redo", "redo", "Ctrl+Y")] {
        let (enabled, label) = if redo { (s.undo.can_redo(), s.undo.redo_label()) } else { (s.undo.can_undo(), s.undo.undo_label()) };
        let tip = label.map_or_else(|| format!("{name}: nothing to {verb} ({keys})"), |l| format!("{name}: {l} ({keys})"));
        let r = ui.add_enabled_ui(enabled, |ui| ibtn(ui, icon, &tip, false)).inner;
        if r.clicked() {
            steps = Some((redo, 1));
        }
        if enabled {
            kit::context_menu(&r, |ui| history_list(ui, &s.undo, redo, &mut steps));
        }
    }
    if let Some((redo, n)) = steps {
        s.undo_redo_by(redo, n);
    }
}

/// The entries to undo (or redo), nearest first; picking one takes every step up to it.
fn history_list(ui: &mut Ui, undo: &UndoStack, redo: bool, steps: &mut Option<(bool, usize)>) {
    let saved = undo.saved_entry().filter(|s| s.0 == redo).map(|s| s.1);
    let labels: Vec<&str> = if redo { undo.redo_labels().collect() } else { undo.undo_labels().collect() };
    let height = ui.ctx().content_rect().height() * 0.6;
    egui::ScrollArea::vertical().max_height(height).min_scrolled_height(height).show(ui, |ui| {
        for (i, label) in labels.into_iter().enumerate() {
            let item = kit::item(label).icon((saved == Some(i)).then_some("save"));
            if ui.push_id(i, |ui| item.show(ui)).inner {
                *steps = Some((redo, i + 1));
                kit::close_all(ui.ctx());
            }
        }
    });
}

/// A toggle icon button bound to `value`; true when it was clicked.
fn toggle(ui: &mut Ui, icon: &str, tip: &str, value: &mut bool) -> bool {
    let clicked = ibtn(ui, icon, tip, *value).clicked();
    if clicked {
        *value = !*value;
    }
    clicked
}

fn transport(ui: &mut Ui, s: &mut Session) {
    let playing = s.player.as_ref().is_some_and(|p| p.is_playing());
    if ibtn(ui, "skip-start", "Back to start", false).clicked() {
        s.seek(0.0);
    }
    if kit::play_button(ui, playing).clicked() {
        s.toggle_play();
    }
    if ibtn(ui, "stop", "Stop", false).clicked() {
        s.stop();
    }
    sep(ui);
    let has_region = s.region.is_some();
    let play_region = ui
        .add_enabled_ui(has_region, |ui| {
            ibtn(ui, "play-selection", if has_region { "Play selection: Ctrl+Space looped, Shift+Space once" } else { "Select a region first: drag on the overview" }, false)
        })
        .inner;
    if play_region.clicked() {
        let looped = s.ui.loop_enabled;
        s.play_selection(looped);
    }
    if toggle(ui, "loop", "Repeat the whole file, or the selection when played with Ctrl+Space or the play-selection button", &mut s.ui.loop_enabled) {
        s.player_resync(false);
    }
    let mut follow = s.prefs().follow_playhead;
    if toggle(ui, "follow-playhead", "Follow the playhead", &mut follow) {
        s.prefs_mut().follow_playhead = follow;
    }
}

fn speed(ui: &mut Ui, s: &mut Session) {
    let mut speed = s.ui.speed;
    let range = fretscribe_core::SPEED_RANGE;
    let scale = Scale { range, default: 1.0, step: 0.05, log: false };
    Field::new(&format!("{speed:.2}×"), "Playback speed (double-click to reset, scroll to change)").width(80.0).slider(ui, "speed", &mut speed, "0.25×", "1.5×", scale);
    let kept = s.prefs().keep_pitch;
    let mut keep = kept;
    toggle(ui, "keep-pitch", "Pitch-preserving slowdown", &mut keep);
    if speed != s.ui.speed || keep != kept {
        s.set_speed(speed, keep);
    }
}

fn grid(ui: &mut Ui, s: &mut Session) {
    let left = grid_left(ui.ctx());
    if left {
        edit_button(ui, s);
        sep(ui);
    }
    for (triplet, id, tip) in [(false, "snap_straight", "Straight division (right-click: none / back)"), (true, "snap_triplet", "Triplet division (right-click: none / back)")] {
        let (choices, selected) = divisions(s, triplet);
        let items: Vec<String> = choices.iter().copied().map(division_text).collect();
        let default = fretscribe_core::SnapGrid::default();
        let default = if triplet { default.triplet() } else { default.straight() };
        let reset = choices.iter().position(|c| *c == default).unwrap_or(0);
        let (r, picked) = Field::new(&items[selected], tip).reset(reset).dropdown(ui, id, &items, Some(selected));
        set_division(ui, s, triplet, &r, picked);
    }
    if s.edit_measures {
        sep(ui);
        note_policy(ui, s);
        measure_tools(ui, s);
    }
    if !left {
        sep(ui);
        edit_button(ui, s);
    }
}

fn edit_button(ui: &mut Ui, s: &mut Session) {
    if ibtn(ui, "edit-measures", "Edit measures (M): move barlines, change tempos and signatures (Esc leaves)", s.edit_measures).clicked() {
        s.edit_measures = !s.edit_measures;
    }
}

/// Whether barline and tempo edits carry the notes along.
fn note_policy(ui: &mut Ui, s: &mut Session) {
    let follow = s.ui.note_policy == NotePolicy::FollowGrid;
    let (icon, tip, other) = if follow {
        ("follow-grid", "Notes follow the grid (click: they stay with the audio)", NotePolicy::KeepAudioPosition)
    } else {
        ("stay-with-audio", "Notes stay with the audio (click: they follow the grid)", NotePolicy::FollowGrid)
    };
    if ibtn(ui, icon, tip, false).clicked() {
        s.ui.note_policy = other;
    }
}

/// The controls of "Edit measures".
fn measure_tools(ui: &mut Ui, s: &mut Session) {
    let invalid = parse_tempo(&s.project.analyse_tempo).is_err();
    let opts = FieldOpts { width: 152.0, height: kit::BUTTON, invalid, left: 10, right: 10, commit: &|_| None, tip: TEMPO_TIP, placeholder: TEMPO_PLACEHOLDER };
    let tempo = s.project.analyse_tempo.clone();
    text_field(ui, opts, |_| {}, &mut s.project.analyse_tempo, |_| {});
    let mut changed = tempo != s.project.analyse_tempo;
    analysis_menu(ui, s, "auto-tempo", "Auto tempo: detects the tempo of the beat-analysis tracks", Session::request_tempo, tempo_list);
    let items: Vec<String> = std::iter::once(AUTO).chain(SIGNATURES).map(str::to_owned).collect();
    let current = time_sig_text(s.project.analyse_sig);
    let selected = items.iter().position(|i| *i == current);
    if let (_, Some(i)) = Field::new(&current, "Time signature of the analysis").width(64.0).reset(0).dropdown(ui, "analyse_sig", &items, selected) {
        s.project.analyse_sig = time_sig_choice(&items[i]).ok().flatten();
        changed |= items[i] != current;
    }
    if changed {
        s.mark_dirty();
    }
    let running = s.jobs.analyse.is_some();
    let analyse = ui.add_enabled_ui(!running, |ui| ibtn(ui, "detect", "Analyse: find the measures again and align them to the onsets, keeping the points and locked measures", false)).inner;
    if running {
        spinner_over(ui, analyse.rect);
    } else if analyse.clicked() {
        s.request_analyse();
    }
    if ibtn(ui, "add-barline", "Barline at playhead: a point the analysis must put a barline on", false).clicked() {
        s.add_point(s.ui.playhead_sec);
    }
    let points = !s.project.harmony.pins.is_empty();
    if ui.add_enabled_ui(points, |ui| ibtn(ui, "close", "Clear all points", false)).inner.clicked() {
        s.clear_points();
    }
}

fn spinner_over(ui: &mut Ui, rect: egui::Rect) {
    egui::Spinner::new().size(14.0).color(theme::accent()).paint_at(ui, egui::Rect::from_center_size(rect.center(), egui::vec2(14.0, 14.0)));
}

/// A hint label with some air on both sides.
fn padded_hint(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    hint(ui, text);
    ui.add_space(6.0);
}

fn display(ui: &mut Ui, s: &mut Session) {
    let mut changed = false;
    padded_hint(ui, "Levels");
    changed |= levels_slider(ui, &mut s.ui.spectro_black, &mut s.ui.spectro_white).tip(LEVELS_TIP).changed();
    padded_hint(ui, "Gamma");
    let previous_gamma = s.prefs().spectro_gamma;
    let mut gamma = previous_gamma;
    let scale = Scale { range: GAMMA_MIN..=GAMMA_MAX, default: GAMMA_DEFAULT, step: 0.05, log: true };
    Field::new(&format!("{gamma:.2}"), GAMMA_TIP).width(80.0).slider(ui, "gamma", &mut gamma, "", "", scale);
    gamma = clamp_gamma(gamma);
    if gamma != previous_gamma {
        s.prefs_mut().spectro_gamma = gamma;
        changed = true;
    }
    padded_hint(ui, "Q");
    let q_range = fretscribe_core::Q_RANGE;
    let mut q = s.ui.spectro_q;
    let scale = Scale { range: q_range.clone(), default: fretscribe_analysis::SpectrogramParams::default().q, step: 0.1, log: true };
    Field::new(&format!("{q:.0}"), Q_TIP).width(64.0).slider(ui, "q", &mut q, "", "", scale);
    s.ui.spectro_q = q.clamp(*q_range.start(), *q_range.end());
    let (open_id, open) = (fretscribe_ui::kit::uid("lut_menu_was_open"), kit::field_open(ui, "lut"));
    if open && !ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false) {
        s.luts = crate::luts::LutSet::scan(s.luts.dir.clone().as_deref());
    }
    ui.data_mut(|d| d.insert_temp(open_id, open));
    let names = s.luts.names().to_vec();
    let current = s.luts.index_of(&s.prefs().lut_name);
    let (_, picked) =
        Field::new(&names[current], "Spectrogram colour map").icon("string-colors").reset(s.luts.index_of(&crate::settings::Settings::default().lut_name)).dropdown(ui, "lut", &names, Some(current));
    if let Some(i) = picked {
        s.prefs_mut().lut_name = names[i].clone();
        changed = true;
    }
    if changed {
        s.display_changed();
    }
}

/// Two-handle range slider over 0..=1; the handles never cross and keep `MIN_LEVELS_GAP` apart.
fn levels_slider(ui: &mut Ui, black: &mut f32, white: &mut f32) -> egui::Response {
    let (rect, mut response) = ui.allocate_exact_size(egui::vec2(120.0, kit::BUTTON), egui::Sense::click_and_drag());
    if kit::double_clicked(&response) {
        (*black, *white) = (0.0, 1.0);
        response.mark_changed();
    } else if let Some(p) = response.interact_pointer_pos().filter(|_| response.dragged() || response.clicked()) {
        let v = kit::slider_at(rect, p.x);
        if (v - *black).abs() <= (v - *white).abs() {
            *black = v.min(*white - MIN_LEVELS_GAP).max(0.0);
        } else {
            *white = v.max(*black + MIN_LEVELS_GAP).min(1.0);
        }
        response.mark_changed();
    }
    kit::paint_slider(ui, rect, &[*black, *white], response.hovered() || response.dragged());
    let levels = Levels::new(*black, *white);
    let (b, w) = levels.to_db(&fretscribe_analysis::SpectrogramParams::default());
    response.tip(format!("{b:.0} dB to {w:.0} dB"))
}

fn tuning(ui: &mut Ui, s: &mut Session) {
    tuning_field(ui, s);
    let mut capo = s.project.capo;
    capo_stepper(ui, &mut capo);
    if capo != s.project.capo {
        s.set_tuning_capo(s.project.tuning.clone(), capo);
    }
    reference_control(ui, s);
}

/// The text being edited in a toolbar field while it has the caret (it shows the project's value otherwise).
fn edit_buffer(ui: &Ui, id: &str, current: impl FnOnce() -> String) -> (egui::Id, String) {
    let key = fretscribe_ui::kit::uid(("toolbar_edit", id));
    (key, ui.data(|d| d.get_temp::<String>(key)).unwrap_or_else(current))
}

fn keep_buffer(ui: &Ui, key: egui::Id, edit: &egui::Response, text: String) {
    // `has_focus` locks the context, so it must be read before `data_mut` takes the same lock (else: deadlock).
    let focused = edit.has_focus();
    ui.data_mut(|d| {
        if focused {
            d.insert_temp(key, text);
        } else {
            d.remove::<String>(key);
        }
    });
}

fn field_icon(ui: &mut Ui, name: &str) {
    ui.add(egui::Image::new(kit::icon(name)).fit_to_exact_size(egui::vec2(16.0, 16.0)));
}

/// Typed tuning ("E A D G B e") with a preset list, like the new-project form.
fn tuning_field(ui: &mut Ui, s: &mut Session) {
    let current = s.project.tuning.clone();
    let instrument = instrument(&current);
    let (key, mut text) = edit_buffer(ui, "tuning", || tuning_text(&current));
    let presets = preset_texts(instrument);
    let items: Vec<String> = presets.iter().map(|p| p.0.to_owned()).collect();
    let selected = presets.iter().position(|p| p.1 == text);
    let parsed = parse_tuning(&text, instrument);
    let name = parsed.as_ref().map(|t| t.name.clone()).unwrap_or_default();
    let normalise = |t: &str| normalise_tuning(t, instrument);
    let opts = FieldOpts {
        width: 260.0,
        height: kit::BUTTON,
        invalid: parsed.is_err(),
        left: 10,
        right: 4,
        commit: &normalise,
        tip: "Tuning: type the notes from the lowest string to the highest (e.g. DADGAD), or pick a preset",
        placeholder: "",
    };
    let mut preset_pick = None;
    let edit = text_field(
        ui,
        opts,
        |ui| field_icon(ui, "tuning"),
        &mut text,
        |ui| {
            preset_pick = dropdown(ui, "tuning_preset", "", Some(28.0), &items, selected, Dd::RIGHT);
            ui.label(egui::RichText::new(&name).small().color(theme::HINT));
        },
    );
    if let Some(i) = preset_pick {
        text.clone_from(&presets[i].1);
    }
    keep_buffer(ui, key, &edit, text.clone());
    if edit.lost_focus() || preset_pick.is_some() {
        match parse_tuning(&text, instrument) {
            Ok(t) if t.open_strings != current.open_strings => s.set_tuning_capo(t, s.project.capo),
            Ok(_) => {}
            Err(e) => s.toast(e, true),
        }
    }
}

/// "[capo icon] 0 [-] [+]" in a field-styled frame; the buttons grey out when they would do nothing.
fn capo_stepper(ui: &mut Ui, capo: &mut u8) {
    const MAX: u8 = MAX_CAPO;
    let frame = egui::Frame::new()
        .fill(theme::INPUT_BG)
        .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
        .corner_radius(theme::CONTROL_RADIUS)
        .inner_margin(egui::Margin { left: 12, right: 4, top: 4, bottom: 4 })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.add(egui::Image::new(kit::icon("capo")).fit_to_exact_size(egui::vec2(16.0, 16.0)));
            // Fixed width (room for "12" plus padding) so the field never resizes.
            let text = egui::RichText::new(capo.to_string()).font(kit::medium13());
            let value = ui.add_sized([30.0, 26.0], egui::Label::new(text).sense(egui::Sense::click()));
            kit::reset_on_double_click(ui, &value, capo, 0);
            let (can_down, can_up) = (*capo > 0, *capo < MAX);
            if ui.add_enabled_ui(can_down, |ui| kit::ibtn_sized(ui, "minus", "Capo down", false, 26.0, 18.0)).inner.clicked() {
                *capo -= 1;
            }
            if ui.add_enabled_ui(can_up, |ui| kit::ibtn_sized(ui, "plus", "Capo up", false, 26.0, 18.0)).inner.clicked() {
                *capo += 1;
            }
        });
    frame.response.tip("Capo: the fret the capo is on. Fret numbers keep counting from the nut");
}

const REFERENCE_TIP: &str = "Reference pitch (A4): Hz, or cents from 440 (e.g. -14c). Scroll to change by 0.5 Hz";

/// "A = 440.0 Hz" typed (Hz, or cents from 440 like "-14c"), plus the detect button.
fn reference_control(ui: &mut Ui, s: &mut Session) {
    let hz = s.project.reference_hz;
    let (key, mut text) = edit_buffer(ui, "reference", || format!("{hz:.1}"));
    let normalise = |t: &str| parse_reference(t).map(|v| format!("{v:.1}"));
    let opts = FieldOpts { width: 176.0, height: kit::BUTTON, invalid: parse_reference(&text).is_none(), left: 10, right: 10, commit: &normalise, tip: REFERENCE_TIP, placeholder: "" };
    let edit = text_field(
        ui,
        opts,
        |ui| {
            field_icon(ui, "tuning-fork");
            hint(ui, "A =");
        },
        &mut text,
        |ui| hint(ui, "Hz"),
    );
    keep_buffer(ui, key, &edit, text.clone());
    let mut scrolled = hz;
    if kit::wheel_value(ui, &edit, &mut scrolled, &(400.0..=480.0), 0.5, false) {
        s.set_reference_hz(scrolled);
    } else if edit.lost_focus() {
        match parse_reference(&text) {
            Some(v) if (v - hz).abs() >= 0.05 => s.set_reference_hz(v),
            Some(_) => {}
            None => s.toast("Reference must be 400-480 Hz (or cents like -14c)", true),
        }
    }
    analysis_menu(ui, s, "detect", "Estimates the reference pitch over the selected region (or the whole source track)", Session::request_pitch, pitch_list);
}

/// A button whose analysis results drop down under it; `request` runs the analysis (or reuses its result) when it opens.
fn analysis_menu(ui: &mut Ui, s: &mut Session, icon: &str, tip: &str, request: fn(&mut Session), list: fn(&mut Ui, &mut Session) -> Option<()>) {
    let id = ui.scope_id().with(icon);
    let r = ibtn(ui, icon, tip, kit::is_open(ui.ctx(), id));
    if r.clicked() {
        kit::toggle(ui.ctx(), id);
        if kit::is_open(ui.ctx(), id) {
            request(s);
        }
    }
    kit::menu(ui, id, &r, false, 0.0, |ui| {
        if list(ui, s).is_some() {
            kit::close_current(ui.ctx());
        }
    });
}

/// The detected tempos; Some when one was picked.
fn tempo_list(ui: &mut Ui, s: &mut Session) -> Option<()> {
    if s.jobs.tempo.is_some() {
        kit::busy_row(ui, "Detecting the tempo\u{2026}");
        return None;
    }
    let cands = s.analyses.tempo.as_ref().map(|(_, c)| c.clone()).unwrap_or_default();
    if cands.is_empty() {
        let why = if s.tempo_key().is_empty() { "No track is enabled for beat analysis" } else { "Could not detect a tempo" };
        kit::popup_hint(ui, why);
        return None;
    }
    let current = s.project.measures.first().map_or(0.0, |m| m.tempo_bpm);
    kit::section_label(ui, "Detected tempo");
    let pick = cands.iter().take(5).find(|&&(bpm, conf)| kit::item(&format!("{bpm:.1} BPM")).check((bpm - current).abs() < 0.05).shortcut(&format!("{:.0}%", conf * 100.0)).show(ui)).map(|c| c.0);
    kit::popup_hint(ui, "The detector may find half or double the tempo.");
    let bpm = pick?;
    s.edit("Auto tempo", |p| p.set_tempo_scoped(0, bpm, fretscribe_core::Propagation::Following, NotePolicy::KeepAudioPosition).map(|_| ()));
    Some(())
}

/// The estimated reference pitch and the default; Some when one was picked.
fn pitch_list(ui: &mut Ui, s: &mut Session) -> Option<()> {
    let hz = s.project.reference_hz;
    let mut pick = None;
    if s.jobs.pitch.is_some() {
        kit::busy_row(ui, "Estimating the pitch\u{2026}");
    } else if let Some((_, est)) = &s.analyses.pitch {
        kit::section_label(ui, "Detected");
        if kit::item(&format!("{:.1} Hz", est.a4_hz)).check((hz - est.a4_hz).abs() < 0.05).shortcut(&format!("{:+.0} c \u{b7} {:.0}%", est.cents, est.confidence * 100.0)).show(ui) {
            pick = Some(est.a4_hz);
        }
        kit::popup_hint(
            ui,
            "Only offsets within +/-50 cents of 440 are found. A recording a half step down, or played with a capo, reads about 0 cents: use the tuning presets and the capo for that.",
        );
    } else {
        kit::popup_hint(ui, "The source track is not loaded yet");
    }
    kit::separator(ui);
    if kit::item("440.0 Hz").check((hz - 440.0).abs() < 0.05).shortcut("Default").show(ui) {
        pick = Some(440.0);
    }
    s.set_reference_hz(pick?);
    Some(())
}

/// "437.5" (Hz) or "-14c" (cents from 440), validated to 400-480 Hz.
pub fn parse_reference(text: &str) -> Option<f32> {
    let t = text.trim().trim_end_matches("Hz").trim();
    let hz = match t.strip_suffix(['c', 'C']) {
        Some(cents) => fretscribe_core::ref_from_cents(cents.trim().parse().ok()?).a4_hz(),
        None => t.parse().ok()?,
    };
    (400.0..=480.0).contains(&hz).then_some(hz)
}

fn listening(ui: &mut Ui, s: &mut Session) {
    let single = s.project.tracks.len() == 1;
    let before = (s.ui.synth_on, s.ui.synth_volume);
    let mut changed = ui.add_enabled_ui(!s.ui.synth_solo, |ui| toggle(ui, "synth", "Plays the transcribed notes over the audio", &mut s.ui.synth_on)).inner;
    if ibtn(ui, "solo", "Solo: only the synth is heard, the tracks are muted (the synth is heard whatever its switch says)", s.ui.synth_solo).clicked() {
        s.set_synth_solo(!s.ui.synth_solo);
    }
    let defaults = fretscribe_core::UiState::default();
    let unit = |default| Scale { range: 0.0..=1.0, default, step: 0.05, log: false };
    let volume = s.ui.synth_volume;
    Field::new(&format!("{:.0}%", volume * 100.0), "Synth volume over the audio").width(80.0).slider(ui, "synth_mix", &mut s.ui.synth_volume, "0%", "100%", unit(defaults.synth_volume));
    let presets = SynthPreset::all();
    let names = presets.map(|p| p.name().to_owned());
    let current = SynthPreset::from_name(&s.ui.synth_preset);
    if let (_, Some(i)) = Field::new(current.name(), "Sound of the synth").reset(SynthPreset::from_name(&defaults.synth_preset) as usize).dropdown(ui, "synth_sound", &names, Some(current as usize)) {
        s.ui.synth_preset = names[i].clone();
        changed = true;
    }
    let mut auto_vibrato = s.prefs().auto_vibrato;
    if toggle(ui, "auto-vibrato", "Auto vibrato: the synth adds vibrato to held single notes", &mut auto_vibrato) {
        s.prefs_mut().auto_vibrato = auto_vibrato;
        s.rebuild_performance();
    }
    sep(ui);
    let tip = if single && !s.ui.focus_enabled { format!("{FOCUS_TIP} Most useful on a full mix.") } else { FOCUS_TIP.to_owned() };
    changed |= toggle(ui, "guitar-focus", &tip, &mut s.ui.focus_enabled);
    let mut strength = s.ui.focus_strength;
    Field::new(&format!("{:.0}%", strength * 100.0), "Guitar focus strength").width(80.0).slider(ui, "focus_strength", &mut strength, "0%", "100%", unit(defaults.focus_strength));
    if strength != s.ui.focus_strength {
        s.ui.focus_strength = strength;
        changed = true;
    }
    if changed || before != (s.ui.synth_on, s.ui.synth_volume) {
        s.player_resync(false);
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/app/toolbar.rs"]
mod tests;
