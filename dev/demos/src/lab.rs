//! The synth lab without its window: audition figures, copy operations, the "changed" view, the
//! Rust export and the loudness numbers.

use std::fmt::Write as _;
use std::sync::Arc;

use fretscribe_audio::sound::{Addr, Art, Change, Layer, Scope, PARAMS, STRINGS, TOP_FRET};
use fretscribe_audio::{NoteSynth, SoundSet};
use fretscribe_core::perform::{performance_with, PlayedNote};
use fretscribe_core::{GraceKind, GraceNote, Legato, LegatoLink, Note, PitchRef, Project, Technique, TimePos, TimeSignature, Track, TrackRole, Tuning};

pub const TUNINGS: &[(&str, &[u8])] = &[
    ("Guitar", &[40, 45, 50, 55, 59, 64]),
    ("Guitar 7", &[35, 40, 45, 50, 55, 59, 64]),
    ("Guitar 8", &[30, 35, 40, 45, 50, 55, 59, 64]),
    ("Bass", &[28, 33, 38, 43]),
    ("Bass 5", &[23, 28, 33, 38, 43]),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Figure {
    Normal,
    Hammer,
    Pull,
    Grace,
    Dead,
    PalmMute,
    Harmonic,
    PinchHarmonic,
    Tap,
    Slap,
    Pop,
    Ghost,
    Vibrato,
    SlideLegato,
    SlideShift,
    Bend,
    PreBend,
}

impl Figure {
    pub const ALL: &[(Self, &str)] = &[
        (Self::Normal, "Normal"),
        (Self::Hammer, "Hammer-on"),
        (Self::Pull, "Pull-off"),
        (Self::Grace, "Grace"),
        (Self::Dead, "Dead"),
        (Self::PalmMute, "Palm mute"),
        (Self::Harmonic, "Harmonic"),
        (Self::PinchHarmonic, "Pinch harmonic"),
        (Self::Tap, "Tap"),
        (Self::Slap, "Slap"),
        (Self::Pop, "Pop"),
        (Self::Ghost, "Ghost"),
        (Self::Vibrato, "Vibrato"),
        (Self::SlideLegato, "Slide (legato)"),
        (Self::SlideShift, "Slide (shift)"),
        (Self::Bend, "Bend"),
        (Self::PreBend, "Pre-bend"),
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Single,
    /// The figure on up to three neighbouring strings at once.
    Chord,
    /// The figure walking up the neck.
    Phrase,
    /// The figure's string, one note per fret.
    Sweep,
}

#[derive(Clone, Debug)]
pub struct Audition {
    pub figure: Figure,
    pub variant: Variant,
    pub tuning: usize,
    pub string: u8,
    pub fret: u8,
    pub velocity: Option<u8>,
}

/// Beats a figure takes, at 120 bpm.
const FIGURE_BEATS: f64 = 2.0;
const BEAT_SEC: f64 = 0.5;

/// Adds the figure's notes at `beat`, `fret` of `string`.
fn add(notes: &mut Vec<Note>, measure: u64, figure: Figure, string: u8, open: u8, fret: u8, beat: f64) {
    let note = |notes: &mut Vec<Note>, fret: u8, from: f64, len: f64| {
        let id = notes.len() as u64 + 1;
        let mut n = Note::new(id, open.saturating_add(fret).min(127), TimePos::at(measure, beat + from), TimePos::at(measure, beat + from + len));
        n.string_fret = Some((string, fret));
        notes.push(n);
        notes.len() - 1
    };
    use Figure::*;
    match figure {
        Normal | Ghost | Vibrato => {
            let i = note(notes, fret, 0.0, 1.5);
            (notes[i].ghost, notes[i].vibrato) = (figure == Ghost, figure == Vibrato);
        }
        Hammer | Pull => {
            let (a, b) = if figure == Hammer { (fret, fret + 2) } else { (fret + 2, fret) };
            let (x, y) = (note(notes, a, 0.0, 0.5), note(notes, b, 0.5, 1.0));
            let kind = if figure == Hammer { Legato::HammerOn } else { Legato::PullOff };
            notes[y].legato = Some(LegatoLink { kind, from: notes[x].id });
        }
        Grace => {
            let (g, main) = (note(notes, fret, 0.375, 0.125), note(notes, fret + 2, 0.5, 1.0));
            notes[g].grace_of = Some(GraceNote { kind: GraceKind::Acciaccatura, main: notes[main].id, on_beat: false });
        }
        Dead | PalmMute | Harmonic | PinchHarmonic | Tap | Slap | Pop => {
            let technique = match figure {
                Dead => Technique::Dead,
                PalmMute => Technique::PalmMute,
                Harmonic => Technique::Harmonic,
                PinchHarmonic => Technique::PinchHarmonic,
                Tap => Technique::Tap,
                Slap => Technique::Slap,
                _ => Technique::Pop,
            };
            for k in 0..3 {
                let i = note(notes, fret, 0.5 * f64::from(k), 0.5);
                notes[i].technique = Some(technique);
            }
        }
        SlideLegato | SlideShift | Bend => {
            let (to, technique) = match figure {
                SlideLegato => (fret + 3, Technique::Slide),
                SlideShift => (fret + 3, Technique::ShiftSlide),
                _ => (fret + 2, Technique::Bend),
            };
            let (a, b) = (note(notes, fret, 0.0, 0.75), note(notes, to, 0.75, 0.75));
            (notes[a].technique, notes[a].link_to) = (Some(technique), Some(notes[b].id));
        }
        PreBend => {
            let (main, start) = (note(notes, fret + 2, 0.0, 1.5), note(notes, fret, 0.0, 1.0 / 48.0));
            notes[start].grace_of = Some(GraceNote { kind: GraceKind::PreBend, main: notes[main].id, on_beat: false });
        }
    }
}

/// The audition as a project, so the performance rules are what is heard. Also its length in seconds.
pub fn project(a: &Audition) -> (Project, f64) {
    let open = TUNINGS[a.tuning].1;
    let string = usize::from(a.string).min(open.len() - 1);
    // `(string, fret)` of each repetition, one figure after the other; a chord's strings share a slot.
    let places: Vec<(usize, u8, u8)> = match a.variant {
        Variant::Single => vec![(string, a.fret, 0)],
        Variant::Chord => {
            let first = string.min(open.len().saturating_sub(3));
            (first..open.len().min(first + 3)).map(|s| (s, a.fret, 0)).collect()
        }
        Variant::Phrase => [0, 3, 5, 7].iter().zip(0..).map(|(&up, k)| (string, a.fret + up, k)).collect(),
        Variant::Sweep => (0..=TOP_FRET).map(|f| (string, f, f)).collect(),
    };
    let beats = if a.variant == Variant::Sweep { 0.5 } else { FIGURE_BEATS };
    let slots = places.iter().map(|p| p.2).max().unwrap_or(0);
    let seconds = (f64::from(slots) + 1.0) * beats * BEAT_SEC;
    let mut project = Project::new(Track::new(1, "Lab", TrackRole::Guitar), seconds + 2.0, 120.0, TimeSignature::COMMON);
    project.tuning = Tuning { name: TUNINGS[a.tuning].0.to_owned(), open_strings: open.to_vec() };
    let measure = project.measures[0].id;
    for (s, fret, slot) in places {
        let beat = f64::from(slot) * beats;
        if a.variant == Variant::Sweep {
            let id = project.notes.len() as u64 + 1;
            let mut n = Note::new(id, open[s] + fret, TimePos::at(measure, beat), TimePos::at(measure, beat + beats));
            n.string_fret = Some((s as u8, fret));
            project.notes.push(n);
        } else {
            add(&mut project.notes, measure, a.figure, s as u8, open[s], fret.min(TOP_FRET - 3), beat);
        }
    }
    (project, seconds)
}

/// What the player is given, and the figure's length.
pub fn played(set: &SoundSet, a: &Audition) -> (Vec<PlayedNote>, f64) {
    let (project, seconds) = project(a);
    let mut notes = performance_with(&project, false, &set.perform_tuning());
    if let Some(v) = a.velocity {
        notes.iter_mut().for_each(|n| n.velocity = v);
    }
    (notes, seconds)
}

pub fn render(set: &SoundSet, instrument: &str, a: &Audition, rate: u32) -> Vec<f32> {
    let (notes, seconds) = played(set, a);
    NoteSynth::render_offline(&notes, set, instrument, rate, PitchRef::default(), seconds)
}

/// `[RMS 0-50 ms, peak 0-50 ms, RMS 50-500 ms, peak 50-500 ms]` of the first note.
pub fn loudness(set: &SoundSet, instrument: &str, a: &Audition, rate: u32) -> [f32; 4] {
    let (mut notes, _) = played(set, a);
    // The note that carries the articulation: the last of a hammer-on, pull-off or grace.
    if matches!(a.figure, Figure::Hammer | Figure::Pull | Figure::Grace) {
        notes.drain(..notes.len().saturating_sub(1));
    }
    notes.truncate(1);
    let Some(note) = notes.first_mut() else { return [0.0; 4] };
    let shift = note.start_sec;
    note.start_sec = 0.0;
    note.end_sec -= shift;
    note.pitch_curve.iter_mut().for_each(|p| p.0 -= shift);
    let audio = NoteSynth::render_offline(&notes, set, instrument, rate, PitchRef::default(), 0.5);
    let split = (0.05 * f64::from(rate)) as usize;
    let level = |x: &[f32]| [(x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32).sqrt(), x.iter().fold(0.0, |m, s| m.max(s.abs()))];
    let ([a0, a1], [b0, b1]) = (level(&audio[..split]), level(&audio[split..]));
    [a0, a1, b0, b1]
}

pub fn db(value: f32, reference: f32) -> f32 {
    20.0 * (value.max(1e-6) / reference.max(1e-6)).log10()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Levels {
    /// Each articulation against a normal note there, in dB.
    pub figures: Vec<(&'static str, [f32; 4])>,
    /// A normal note on each string at the same fret, against the selected string's.
    pub strings: Vec<[f32; 4]>,
}

pub fn levels(set: &SoundSet, instrument: &str, a: &Audition, rate: u32) -> Levels {
    let of = |figure, string| loudness(set, instrument, &Audition { figure, string, variant: Variant::Single, velocity: a.velocity, ..*a }, rate);
    let normal = of(Figure::Normal, a.string);
    let relative = |l: [f32; 4]| std::array::from_fn(|i| db(l[i], normal[i]));
    Levels {
        figures: Figure::ALL[..12].iter().map(|&(f, name)| (name, relative(of(f, a.string)))).collect(),
        strings: (0..TUNINGS[a.tuning].1.len()).map(|s| relative(of(Figure::Normal, s as u8))).collect(),
    }
}

/// Magnitudes in dB at `bins` log-spaced frequencies from 40 Hz to 16 kHz (Hann window).
pub fn spectrum(x: &[f32], rate: u32, bins: usize) -> Vec<f32> {
    let n = x.len().max(2);
    (0..bins)
        .map(|b| {
            let freq = 40.0 * 400f32.powf(b as f32 / (bins - 1) as f32);
            let step = std::f32::consts::TAU * freq / rate as f32;
            let (mut re, mut im) = (0.0, 0.0);
            for (i, &s) in x.iter().enumerate() {
                let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / (n - 1) as f32).cos();
                let (sin, cos) = (step * i as f32).sin_cos();
                re += s * w * cos;
                im += s * w * sin;
            }
            db(re.hypot(im) * 4.0 / n as f32, 1.0)
        })
        .collect()
}

fn layers() -> impl Iterator<Item = Layer> {
    let strings = (0..STRINGS as u8).flat_map(|s| [Layer::Low(s), Layer::High(s)]);
    std::iter::once(Layer::Base).chain(strings).chain(Art::ALL.iter().map(|&a| Layer::Art(a)))
}

/// Every place of one instrument (or of the shared and global part) where `param` can be set.
fn holds(inst: Option<usize>, layer: Layer, param: usize) -> bool {
    match (PARAMS[param].scope, inst, layer) {
        (Scope::Perform, None, Layer::Base) => true,
        (Scope::Tone, None, Layer::Art(_)) => true,
        (Scope::Tone, Some(_), _) => true,
        (Scope::Amp, Some(_), Layer::Base) => true,
        _ => false,
    }
}

pub fn addresses(inst: Option<usize>) -> impl Iterator<Item = Addr> {
    layers().flat_map(move |layer| (0..PARAMS.len()).filter(move |&p| holds(inst, layer, p)).map(move |param| Addr { inst, layer, param }))
}

/// A value that differs from the default set.
#[derive(Clone, Debug, PartialEq)]
pub struct Difference {
    pub instrument: Option<String>,
    pub addr: Addr,
    pub was: Option<Change>,
    pub now: Option<Change>,
}

pub fn differences(set: &SoundSet) -> Vec<Difference> {
    let base = SoundSet::default();
    let mut out = Vec::new();
    for inst in std::iter::once(None).chain((0..set.instruments.len()).map(Some)) {
        let name = inst.map(|i| set.instruments[i].name.clone());
        let original = name.as_deref().map(|n| base.index_of(n));
        for addr in addresses(inst) {
            let was = match original {
                Some(None) => None,
                _ => base.get(Addr { inst: original.flatten(), ..addr }),
            };
            let now = set.get(addr);
            if was != now {
                out.push(Difference { instrument: name.clone(), addr, was, now });
            }
        }
    }
    out
}

pub fn layer_label(layer: Layer) -> String {
    match layer {
        Layer::Base => "all strings".to_owned(),
        Layer::Low(s) => format!("string {} low", s + 1),
        Layer::High(s) => format!("string {} high", s + 1),
        Layer::Art(a) => a.label().to_owned(),
    }
}

pub fn change_label(c: Option<Change>) -> String {
    match c {
        None => "-".to_owned(),
        Some(Change::Mul(v)) => format!("x {v}"),
        Some(Change::Add(v)) => format!("+ {v}"),
        Some(Change::Set(v)) => format!("{v}"),
        Some(Change::Mix { to, amount }) => format!("mix to {to} by {amount}"),
    }
}

fn number(v: f64) -> String {
    format!("{v:?}")
}

/// Code that rebuilds `set` from the default one.
pub fn rust_export(set: &SoundSet) -> String {
    let base = SoundSet::default();
    let text = |s: Option<&str>| s.map_or("None".to_owned(), |s| format!("Some({s:?})"));
    let mut out = "SoundSet::default()\n".to_owned();
    for i in &base.instruments {
        if set.index_of(&i.name).is_none() {
            let _ = writeln!(out, "    .without_instrument({:?})", i.name);
        }
    }
    for i in &set.instruments {
        if base.index_of(&i.name).is_none() || i.parent.is_some() {
            let _ = writeln!(out, "    .with_instrument({:?}, {})", i.name, text(i.parent.as_deref()));
        }
    }
    for d in differences(set) {
        let layer = match d.addr.layer {
            Layer::Base => "Layer::Base".to_owned(),
            Layer::Low(s) => format!("Layer::Low({s})"),
            Layer::High(s) => format!("Layer::High({s})"),
            Layer::Art(a) => format!("Layer::Art(Art::{a:?})"),
        };
        let change = match d.now {
            None => "None".to_owned(),
            Some(Change::Mul(v)) => format!("Some(Change::Mul({}))", number(v)),
            Some(Change::Add(v)) => format!("Some(Change::Add({}))", number(v)),
            Some(Change::Set(v)) => format!("Some(Change::Set({}))", number(v)),
            Some(Change::Mix { to, amount }) => format!("Some(Change::Mix {{ to: {}, amount: {} }})", number(to), number(amount)),
        };
        let _ = writeln!(out, "    .with({}, {layer}, {:?}, {change})", text(d.instrument.as_deref()), PARAMS[d.addr.param].id);
    }
    out
}

/// Replaces what `to` sets with what `from` sets; both are `(instrument, layer)`.
pub fn copy_layer(set: &mut SoundSet, from: (usize, Layer), to: (usize, Layer)) {
    let source = set.clone();
    for param in 0..PARAMS.len() {
        let (a, b) = (Addr { inst: Some(from.0), layer: from.1, param }, Addr { inst: Some(to.0), layer: to.1, param });
        if holds(a.inst, a.layer, param) && holds(b.inst, b.layer, param) {
            set.set(b, source.get(a));
        }
    }
}

fn free_name(set: &SoundSet, wanted: &str) -> String {
    let mut name = wanted.to_owned();
    let mut k = 1;
    while name.is_empty() || set.index_of(&name).is_some() {
        k += 1;
        name = format!("{wanted} {k}");
    }
    name
}

/// A copy of instrument `i`, or an empty one derived from it; returns its index.
pub fn duplicate(set: &mut SoundSet, i: usize, derive: bool) -> usize {
    let source = &set.instruments[i];
    let name = free_name(set, &format!("{} copy", source.name));
    let copy =
        if derive { fretscribe_audio::sound::Instrument { name, parent: Some(source.name.clone()), ..Default::default() } } else { fretscribe_audio::sound::Instrument { name, ..source.clone() } };
    set.instruments.push(copy);
    set.instruments.len() - 1
}

/// Instruments derived from `i` take over what it set, so they sound the same.
pub fn delete(set: &mut SoundSet, i: usize) {
    if set.instruments.len() < 2 {
        return;
    }
    let gone = set.instruments[i].clone();
    for child in 0..set.instruments.len() {
        if set.instruments[child].parent.as_deref() != Some(&gone.name) {
            continue;
        }
        for addr in addresses(Some(i)) {
            let at = Addr { inst: Some(child), ..addr };
            if let (None, Some(c)) = (set.get(at), set.get(addr)) {
                set.set(at, Some(c));
            }
        }
        set.instruments[child].parent = gone.parent.clone();
    }
    set.instruments.remove(i);
}

/// Unchanged if the name is taken or empty.
pub fn rename(set: &mut SoundSet, i: usize, name: &str) {
    if name.is_empty() || set.index_of(name).is_some() {
        return;
    }
    let old = std::mem::replace(&mut set.instruments[i].name, name.to_owned());
    for other in &mut set.instruments {
        if other.parent.as_deref() == Some(&old) {
            other.parent = Some(name.to_owned());
        }
    }
}

pub fn load(path: &std::path::Path) -> Result<(Arc<SoundSet>, Vec<String>), String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    SoundSet::from_json(&text).map(|(set, issues)| (Arc::new(set), issues))
}

#[cfg(test)]
#[path = "../../tests/unit/demos/lab.rs"]
mod tests;
