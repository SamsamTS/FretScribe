//! New-project form logic: parsing, validation and project construction (no UI).

use std::path::{Path, PathBuf};

use fretscribe_analysis::harmony::{HarmonyResult, TempoHint};
use fretscribe_core::{generate_measures, pitch_class_name, PitchRef, Project, TimeSignature, Track, TrackRole, Tuning, A4_RANGE_HZ, MAX_BPM, MIN_BPM};
use fretscribe_notation::tab::presets;

use crate::harmony::{grid_of, Downbeats};

pub const MAX_CAPO: u8 = 12;

/// Only selects the parse defaults and presets; `Project` has no instrument field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Instrument {
    #[default]
    Guitar,
    Bass,
}

impl Instrument {
    fn bottom_string(self) -> i32 {
        match self {
            Self::Guitar => 40,
            Self::Bass => 28,
        }
    }
}

fn parse_note(token: &str) -> Result<(i32, Option<i32>), String> {
    let bad = || format!("'{token}' is not a note (use e.g. E, F#, Bb, E2)");
    let mut chars = token.chars();
    let letter = chars.next().ok_or_else(bad)?.to_ascii_uppercase();
    let base: i32 = match letter {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return Err(bad()),
    };
    let rest = chars.as_str();
    let (shift, digits) = match rest.chars().next() {
        Some('#') => (1, &rest[1..]),
        Some('b') => (-1, &rest[1..]),
        _ => (0, rest),
    };
    let pitch_class = (base + shift).rem_euclid(12);
    let octave = match digits {
        "" => None,
        d if d.len() <= 2 && d.bytes().all(|b| b.is_ascii_digit()) => Some(12 * (d.parse::<i32>().map_err(|_| bad())? + 1) + base + shift),
        _ => return Err(bad()),
    };
    Ok((pitch_class, octave))
}

/// Splits "EADGBe" or "E A D G B e" into note tokens: a lowercase `b` is a flat only inside a
/// separated token ("Bb"), a bare run of letters treats it as the note B.
fn tokenize(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    for chunk in text.split(|c: char| c.is_whitespace() || c == ',').filter(|t| !t.is_empty()) {
        if parse_note(chunk).is_ok() {
            tokens.push(chunk.to_owned());
            continue;
        }
        let mut current = String::new();
        for c in chunk.chars() {
            let continues = c == '#' || c.is_ascii_digit();
            if !continues && !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            current.push(c);
        }
        tokens.extend((!current.is_empty()).then_some(current));
    }
    tokens
}

/// Note names lowest string first (DADGAD); open strings come back in the same order.
pub fn parse_tuning(text: &str, instrument: Instrument) -> Result<Tuning, String> {
    let tokens = tokenize(text);
    if !(4..=8).contains(&tokens.len()) {
        return Err("Enter 4 to 8 notes, lowest string first (e.g. E A D G B E)".to_owned());
    }
    let mut midis: Vec<i32> = Vec::new();
    for token in &tokens {
        let (class, octave) = parse_note(token)?;
        let midi = match (octave, midis.last()) {
            (Some(m), _) => m,
            (None, Some(&prev)) => prev + 1 + (class - prev - 1).rem_euclid(12),
            (None, None) => {
                let bottom = instrument.bottom_string();
                bottom + (class - bottom + 5).rem_euclid(12) - 5
            }
        };
        if !(0..=127).contains(&midi) {
            return Err(format!("'{token}' is out of range"));
        }
        if midis.last().is_some_and(|&prev| midi < prev || midi > prev + 24) {
            return Err(format!("'{token}' must be higher than the string before it"));
        }
        midis.push(midi);
    }
    let open_strings: Vec<u8> = midis.iter().map(|&m| m as u8).collect();
    let name = presets()
        .into_iter()
        .find(|p| p.open_strings == open_strings)
        .map_or_else(|| "Custom".to_owned(), |p| p.name);
    Ok(Tuning { name, open_strings })
}

pub fn tuning_text(tuning: &Tuning) -> String {
    tuning
        .open_strings
        .iter()
        .enumerate()
        .map(|(i, &m)| {
            let name = pitch_class_name(m);
            if i + 1 == tuning.open_strings.len() { name.to_lowercase() } else { name.to_owned() }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn normalise_tuning(text: &str, instrument: Instrument) -> Option<String> {
    parse_tuning(text, instrument).ok().map(|t| tuning_text(&t))
}

pub fn normalise_number(text: &str, decimals: usize) -> Option<String> {
    text.trim().parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| format!("{v:.decimals$}"))
}

/// The text of a choice: "Auto" or "3/4".
pub fn time_sig_text(sig: Option<TimeSignature>) -> String {
    sig.map_or_else(|| AUTO.to_owned(), |s| format!("{}/{}", s.numerator, s.denominator))
}

pub fn normalise_time_sig(text: &str) -> Option<String> {
    time_sig_choice(text).ok().map(time_sig_text)
}

pub fn preset_texts(instrument: Instrument) -> Vec<(&'static str, String)> {
    let all = presets();
    let text = |name: &str| all.iter().find(|t| t.name == name).map(tuning_text).unwrap_or_default();
    match instrument {
        Instrument::Guitar => [
            ("Standard", "Standard"),
            ("Drop D", "Drop D"),
            ("DADGAD", "DADGAD"),
            ("Half step down", "Half-step down"),
            ("Open G", "Open G"),
            ("Open D", "Open D"),
        ]
        .map(|(label, name)| (label, text(name)))
        .to_vec(),
        Instrument::Bass => vec![("Standard", text("Bass 4-string")), ("Drop D", "D A D g".to_owned())],
    }
}

/// `Title - Album by Artist` with missing parts dropped; the flag says the tags were used.
pub fn project_name(title: Option<&str>, album: Option<&str>, artist: Option<&str>, file_stem: &str) -> (String, bool) {
    fn clean(s: Option<&str>) -> Option<&str> {
        s.map(str::trim).filter(|s| !s.is_empty())
    }
    let head = [clean(title), clean(album)].into_iter().flatten().collect::<Vec<_>>().join(" - ");
    let name = match (head.is_empty(), clean(artist)) {
        (true, None) => return (file_stem.trim().to_owned(), false),
        (true, Some(artist)) => artist.to_owned(),
        (false, None) => head,
        (false, Some(artist)) => format!("{head} by {artist}"),
    };
    (name, true)
}

pub fn guess_role(file_name: &str) -> TrackRole {
    let name = file_name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
    if has(&["drum", "perc"]) {
        TrackRole::Drums
    } else if has(&["bass"]) {
        TrackRole::Bass
    } else if has(&["guitar", "gtr"]) {
        TrackRole::Guitar
    } else {
        TrackRole::Other
    }
}

#[derive(Clone, Debug)]
pub struct FormValues {
    pub name: String,
    pub bpm: String,
    pub time_sig: String,
    pub reference_hz: String,
    pub tuning: String,
    pub instrument: Instrument,
    pub capo: u8,
    pub main_path: PathBuf,
    pub extra: Vec<(PathBuf, TrackRole)>,
}

#[derive(Clone, Debug)]
pub struct Validated {
    pub name: String,
    pub tempo: TempoHint,
    /// `None`: found by the analysis.
    pub time_sig: Option<TimeSignature>,
    pub reference_hz: f32,
    pub tuning: Tuning,
    pub capo: u8,
    pub main_path: PathBuf,
    pub extra: Vec<(PathBuf, TrackRole)>,
    pub notation: Option<Notation>,
}

/// Notes to import into the new project.
#[derive(Clone, Debug)]
pub struct Notation {
    pub import: fretscribe_import::Import,
    pub tempo: bool,
    /// The measures take the file's time signatures.
    pub signatures: bool,
    pub file: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormErrors {
    pub name: Option<String>,
    pub bpm: Option<String>,
    pub time_sig: Option<String>,
    pub reference: Option<String>,
    pub tuning: Option<String>,
    pub capo: Option<String>,
    pub main_file: Option<String>,
}

pub fn parse_time_sig(text: &str) -> Result<TimeSignature, String> {
    let bad = || "Use the form 4/4 (denominator 2, 4, 8 or 16)".to_owned();
    let (n, d) = text.split_once('/').ok_or_else(bad)?;
    let sig = TimeSignature::new(n.trim().parse().map_err(|_| bad())?, d.trim().parse().map_err(|_| bad())?);
    if sig.is_valid() && matches!(sig.denominator, 2 | 4 | 8 | 16) {
        Ok(sig)
    } else {
        Err(bad())
    }
}

pub const AUTO: &str = "Auto";
pub const SIGNATURES: [&str; 9] = ["2/4", "3/4", "4/4", "5/4", "6/8", "7/8", "9/8", "12/8", "2/2"];

/// `None` for "Auto".
pub fn time_sig_choice(text: &str) -> Result<Option<TimeSignature>, String> {
    if text.trim().eq_ignore_ascii_case(AUTO) {
        Ok(None)
    } else {
        parse_time_sig(text).map(Some)
    }
}

pub fn parse_tempo(text: &str) -> Result<TempoHint, String> {
    let valid = |v: f64| (MIN_BPM..=MAX_BPM).contains(&v);
    let hint: TempoHint = text.parse().map_err(|e| format!("Type {e}"))?;
    let ok = match hint {
        TempoHint::Auto => true,
        TempoHint::Steady(bpm) => valid(bpm),
        TempoHint::Range(slow, fast) => valid(slow) && valid(fast),
    };
    ok.then_some(hint).ok_or_else(|| format!("Tempos go from {MIN_BPM} to {MAX_BPM} BPM"))
}

/// What `parse_tempo` reads back to `hint`.
pub fn tempo_text(hint: TempoHint) -> String {
    match hint {
        TempoHint::Auto => String::new(),
        TempoHint::Steady(bpm) => format!("{bpm}"),
        TempoHint::Range(slow, fast) => format!("{slow}-{fast}"),
    }
}

fn parse_ranged(text: &str, lo: f64, hi: f64, unit: &str) -> Result<f64, String> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|v| (lo..=hi).contains(v))
        .ok_or_else(|| format!("Enter a number from {lo} to {hi} {unit}"))
}

fn stem(path: &Path) -> String {
    path.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned())
}

impl FormValues {
    #[allow(clippy::result_large_err)]
    pub fn validate(&self, main_readable: bool) -> Result<Validated, FormErrors> {
        let mut errors = FormErrors::default();
        let name = self.name.trim().to_owned();
        errors.name = name.is_empty().then(|| "Enter a name".to_owned());
        let tempo = parse_tempo(&self.bpm).map_err(|e| errors.bpm = Some(e)).ok();
        let time_sig = time_sig_choice(&self.time_sig).map_err(|e| errors.time_sig = Some(e)).ok();
        let (hz_lo, hz_hi) = (f64::from(*A4_RANGE_HZ.start()), f64::from(*A4_RANGE_HZ.end()));
        let reference_hz = parse_ranged(&self.reference_hz, hz_lo, hz_hi, "Hz")
            .ok()
            .and_then(|hz| PitchRef::new(hz as f32).ok())
            .map(|p| p.a4_hz());
        if reference_hz.is_none() {
            errors.reference = Some(format!("Enter a frequency from {hz_lo} to {hz_hi} Hz"));
        }
        let tuning = parse_tuning(&self.tuning, self.instrument).map_err(|e| errors.tuning = Some(e)).ok();
        errors.capo = (self.capo > MAX_CAPO).then(|| format!("Capo must be 0 to {MAX_CAPO}"));
        errors.main_file = if self.main_path.as_os_str().is_empty() {
            Some("Choose an audio file".to_owned())
        } else {
            (!main_readable).then(|| "This audio file can't be read".to_owned())
        };
        match (tempo, time_sig, reference_hz, tuning, errors == FormErrors::default()) {
            (Some(tempo), Some(time_sig), Some(reference_hz), Some(tuning), true) => Ok(Validated {
                name,
                tempo,
                time_sig,
                reference_hz,
                tuning,
                capo: self.capo,
                main_path: self.main_path.clone(),
                extra: self.extra.clone(),
                notation: None,
            }),
            _ => Err(errors),
        }
    }
}

pub struct Built {
    pub project: Project,
    /// The analysed barlines the project uses.
    pub downbeats: Downbeats,
    /// What the user should know about the measures.
    pub warning: Option<&'static str>,
}

/// The measures come from the analysis of the main file, else (none, or it found nothing) they are
/// uniform. A file giving the tempo or the signatures of its notes wins: the analysis then only
/// places the first barline.
pub fn build_project(v: &Validated, audio_len_sec: f64, analysis: Option<&HarmonyResult>) -> Built {
    let track = |path: &Path, role| {
        let mut t = Track::new(1, stem(path), role);
        t.audio_path = Some(path.to_path_buf());
        t
    };
    let grid = analysis.and_then(|a| grid_of(a, v.time_sig, 0.0));
    let warning = match (&grid, analysis) {
        (None, _) => Some("Could not find the measures: a uniform grid was made"),
        (Some(_), Some(a)) if !a.tempo_hint_matched => Some("The tempo was not matched: check the measures (Edit measures)"),
        _ => None,
    };
    let sig = v.time_sig.or_else(|| grid.as_ref()?.measures.first().map(|m| m.time_sig)).unwrap_or(TimeSignature::COMMON);
    let steady = match v.tempo {
        TempoHint::Steady(bpm) => Some(bpm),
        _ => None,
    };
    let mut project = Project::new(track(&v.main_path, TrackRole::Guitar), audio_len_sec, steady.unwrap_or(120.0), sig);
    for (path, role) in &v.extra {
        project.add_track(track(path, *role));
    }
    project.tuning = v.tuning.clone();
    project.capo = v.capo;
    project.reference_hz = v.reference_hz;
    (project.analyse_tempo, project.analyse_sig) = (tempo_text(v.tempo), v.time_sig);

    let mut downbeats = Downbeats::new();
    if let Some(grid) = grid {
        if v.notation.as_ref().is_some_and(|n| n.tempo || n.signatures) {
            let first = &grid.measures[0];
            let bpm = steady.unwrap_or(first.tempo_bpm);
            project.measures = generate_measures(first.start_sec, audio_len_sec, bpm, sig, &mut project.next_measure_id);
        } else {
            project.next_measure_id = grid.measures.iter().map(|m| m.id + 1).max().unwrap_or(1);
            (project.measures, downbeats) = (grid.measures, grid.downbeats);
        }
    }
    if let Some(n) = &v.notation {
        fretscribe_import::place(&mut project, &n.import.project, fretscribe_import::Merge::Replace, n.tempo);
    }
    // Part of the new project, not an edit of it.
    let _ = project.cover_audio(audio_len_sec);
    Built { project, downbeats, warning }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/app/form.rs"]
mod tests;
