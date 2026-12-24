//! What must be played: the transcription turned into sound events, independent of any synth.
//!
//! Notes joined by `link_to` (slide, bend, tie) are one event with a pitch curve; a legato link
//! starts a new, softly attacked event and cuts its source.

use std::collections::{HashMap, HashSet};
use std::f64::consts::{PI, TAU};

use crate::model::{GraceKind, Legato, Note, Project, Technique};
use crate::ring::ring_end_secs;
use crate::tempo::{NoteTimes, TempoMap};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Articulation {
    Normal,
    Muted,
    Dead,
    Harmonic,
    PinchHarmonic,
    Tap,
    /// A percussive attack on a string that rings, like `Pop`.
    Slap,
    Pop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attack {
    Pick,
    Hammer,
    PullOff,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlayedNote {
    pub id: u64,
    pub midi: u8,
    pub start_sec: f64,
    pub end_sec: f64,
    pub velocity: u8,
    pub kind: Articulation,
    pub attack: Attack,
    pub grace: bool,
    pub ghost: bool,
    /// The string, counted from the lowest, and the fret from the nut: they pick the tone.
    pub string: u8,
    pub fret: u8,
    /// `(sec, semitones from midi)` breakpoints: linear between them, held outside. Empty = steady.
    pub pitch_curve: Vec<(f64, f32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PerformTuning {
    pub velocity: u8,
    pub soft_velocity: u8,
    pub grace_velocity: u8,
    pub dead_velocity: u8,
    /// A ghost note's share of its regular velocity, in percent.
    pub ghost_percent: u8,
    pub slap_velocity: u8,
    pub min_ramp_sec: f64,
    pub max_ramp_sec: f64,
    /// Spacing of the breakpoints sampled from smooth curves.
    pub curve_step_sec: f64,
    pub vibrato_hz: f64,
    pub vibrato_cents: f64,
    pub vibrato_delay_sec: f64,
    /// Auto vibrato: the shortest note that gets it, and where along the note it is widest.
    pub auto_vibrato_min_beats: f64,
    pub auto_vibrato_peak: f64,
    pub dead_sec: f64,
    /// A palm-muted note keeps this fraction of its length, at most `palm_mute_max_sec`.
    pub palm_mute_length: f64,
    pub palm_mute_max_sec: f64,
    pub min_note_sec: f64,
}

impl PerformTuning {
    pub const DEFAULT: Self = Self {
        velocity: 100,
        soft_velocity: 72,
        grace_velocity: 70,
        dead_velocity: 60,
        ghost_percent: 40,
        slap_velocity: 120,
        min_ramp_sec: 0.08,
        max_ramp_sec: 0.4,
        curve_step_sec: 0.01,
        vibrato_hz: 5.5,
        vibrato_cents: 35.0,
        vibrato_delay_sec: 0.15,
        auto_vibrato_min_beats: 1.0,
        auto_vibrato_peak: 0.33,
        dead_sec: 0.05,
        palm_mute_length: 0.7,
        palm_mute_max_sec: 0.25,
        min_note_sec: 0.03,
    };
}

/// Times closer than this are the same.
const EPS: f64 = 1e-6;

#[derive(Clone, Copy)]
struct Span<'a> {
    note: &'a Note,
    start: f64,
    end: f64,
}

/// `auto_vibrato` adds a swelling vibrato to held notes that have none and are heard alone.
pub fn performance(project: &Project, auto_vibrato: bool) -> Vec<PlayedNote> {
    performance_with(project, auto_vibrato, &PerformTuning::DEFAULT)
}

pub fn performance_with(project: &Project, auto_vibrato: bool, t: &PerformTuning) -> Vec<PlayedNote> {
    let map = TempoMap::new(&project.measures);
    let times = NoteTimes::build(&project.notes, &map);
    let ring = ring_end_secs(project);
    // Main note -> end of its latest on-the-beat grace note: the main note sounds after it, so the link
    // between them (a slide, a legato) happens there.
    let mut delays: HashMap<u64, f64> = HashMap::new();
    for g in project.notes.iter().filter(|n| n.grace().is_some_and(|g| g.kind == GraceKind::Appoggiatura)) {
        if let (Some(main), Some(end)) = (g.grace().map(|g| g.main), times.end_sec(g.id)) {
            let at = delays.entry(main).or_insert(end);
            *at = at.max(end);
        }
    }
    let spans: HashMap<u64, Span> = project
        .notes
        .iter()
        .filter_map(|note| {
            let (start, end) = (times.start_sec(note.id)?, times.end_sec(note.id)?);
            let start = delays.get(&note.id).map_or(start, |&after| start.max(after.min(end - t.min_note_sec)));
            Some((note.id, Span { note, start, end }))
        })
        .collect();
    // A shift slide ends its note (the destination is picked again). A dead note joined to a real one by a slide marks where the
    // slide starts or ends: it plays as a regular note of the slide.
    let dead = |n: &Note| n.technique == Some(Technique::Dead);
    let markers: HashSet<u64> = project.notes.iter().filter_map(|n| project.note(n.link_to?).filter(|o| dead(o) != dead(n)).map(|o| if dead(n) { n.id } else { o.id })).collect();
    let dead = |n: &Note| dead(n) && !markers.contains(&n.id);
    let joins = |n: &Note| n.link_to.filter(|&to| n.technique != Some(Technique::ShiftSlide) && !dead(n) && !project.note(to).is_some_and(dead));
    let linked: HashSet<u64> = project.notes.iter().filter_map(joins).collect();
    // Legato source -> start of its destination.
    let cuts: HashMap<u64, f64> = project.notes.iter().filter_map(|n| Some((n.legato?.from, spans.get(&n.id)?.start))).collect();
    let auto = auto_vibrato.then(|| {
        let mut notes: Vec<(f64, f64)> = spans.values().filter(|s| s.note.grace().is_none()).map(|s| (s.start, s.end)).collect();
        notes.sort_by(|a, b| a.0.total_cmp(&b.0));
        let rings = ring.iter().filter_map(|(id, &until)| spans.get(id).filter(|s| until > s.end + EPS).map(|s| (s.start, until))).collect();
        AutoVibrato { t, map: &map, notes, rings }
    });
    let mut seen = HashSet::new();
    let mut played: Vec<PlayedNote> = project
        .notes
        .iter()
        .filter(|n| !linked.contains(&n.id) && n.grace_of.is_none_or(|g| g.kind != GraceKind::PreBend))
        .filter_map(|head| {
            let mut chain = Vec::new();
            let mut next = Some(head.id);
            while let Some(span) = next.filter(|id| seen.insert(*id)).and_then(|id| spans.get(&id)) {
                chain.push(*span);
                next = joins(span.note);
            }
            let mut note = event(&chain, &spans, &ring, &cuts, &markers, auto.as_ref(), t)?;
            (note.string, note.fret) = place(project, head);
            Some(note)
        })
        .collect();
    played.sort_by(|a, b| a.start_sec.total_cmp(&b.start_sec).then(a.id.cmp(&b.id)));
    played
}

/// The note's string and its fret from the nut; without a placement, the string that needs the lowest fret.
fn place(project: &Project, note: &Note) -> (u8, u8) {
    let open = &project.tuning.open_strings;
    let lowest_fret = || open.iter().enumerate().filter(|(_, &o)| o.saturating_add(project.capo) <= note.midi).max_by_key(|(_, &o)| o).map_or(0, |(i, _)| i as u8);
    let string = note.string_fret.map(|(s, _)| s).filter(|&s| usize::from(s) < open.len()).unwrap_or_else(lowest_fret);
    (string, note.midi.saturating_sub(open.get(usize::from(string)).copied().unwrap_or(note.midi)))
}

fn event(chain: &[Span], spans: &HashMap<u64, Span>, ring: &HashMap<u64, f64>, cuts: &HashMap<u64, f64>, markers: &HashSet<u64>, auto: Option<&AutoVibrato>, t: &PerformTuning) -> Option<PlayedNote> {
    let (head, last) = (chain.first()?, chain.last()?);
    let kind = match head.note.technique {
        Some(Technique::Dead) if !markers.contains(&head.note.id) => Articulation::Dead,
        Some(Technique::Slap) => Articulation::Slap,
        Some(Technique::Pop) => Articulation::Pop,
        Some(Technique::Tap) => Articulation::Tap,
        Some(Technique::PalmMute) => Articulation::Muted,
        Some(Technique::Harmonic) => Articulation::Harmonic,
        Some(Technique::PinchHarmonic) => Articulation::PinchHarmonic,
        _ => Articulation::Normal,
    };
    let (mut start, mut end) = (head.start, ring.get(&last.note.id).copied().unwrap_or(last.end));
    let muted = last.note.technique == Some(Technique::PalmMute);
    if muted {
        end = last.start + ((last.end - last.start) * t.palm_mute_length).min(t.palm_mute_max_sec);
    }
    if let Some(&cut) = cuts.get(&last.note.id).filter(|&&cut| cut > last.start) {
        end = if muted { end.min(cut) } else { cut };
    }
    // A grace note before the beat is over when its main note starts. One on the beat sounds where it is and
    // delays its main note (`delays`, applied to the spans).
    let main = last.note.grace().filter(|g| g.kind == GraceKind::Acciaccatura).and_then(|g| spans.get(&g.main));
    if let Some(main) = main.filter(|m| chain.iter().all(|s| s.note.id != m.note.id)) {
        if start >= main.start {
            start = main.start - (last.end - last.start);
            end = main.start;
        }
        end = end.min(main.start);
    }
    if kind == Articulation::Dead {
        end = start + t.dead_sec.min((end - start).max(t.min_note_sec));
    }
    let end = end.max(start + t.min_note_sec);
    let soft = head.note.legato.is_some();
    let base = if kind == Articulation::Dead {
        t.dead_velocity
    } else if head.note.grace().is_some() {
        t.grace_velocity
    } else if matches!(kind, Articulation::Slap | Articulation::Pop) {
        t.slap_velocity
    } else if soft {
        t.soft_velocity
    } else {
        t.velocity
    };
    let velocity = if head.note.ghost { (u32::from(base) * u32::from(t.ghost_percent) / 100) as u8 } else { base };
    // A shift slide glides up to its destination's pitch while it ends; the destination is picked again.
    let glide = (chain.len() == 1 && head.note.technique == Some(Technique::ShiftSlide))
        .then(|| head.note.link_to.and_then(|to| spans.get(&to)).filter(|s| s.note.technique != Some(Technique::Dead)))
        .flatten()
        .map(|s| f32::from(s.note.midi) - f32::from(head.note.midi));
    let plain = !muted && matches!(kind, Articulation::Normal | Articulation::Tap | Articulation::Harmonic | Articulation::PinchHarmonic);
    let swell = auto.filter(|a| plain && a.applies(chain, start, end)).map(|_| Wave { from: start, to: end, swell: true });
    Some(PlayedNote {
        id: head.note.id,
        midi: head.note.midi,
        start_sec: start,
        end_sec: end,
        velocity,
        kind,
        attack: match head.note.legato.map(|l| l.kind) {
            None => Attack::Pick,
            Some(Legato::HammerOn) => Attack::Hammer,
            Some(Legato::PullOff) => Attack::PullOff,
        },
        grace: head.note.grace().is_some(),
        ghost: head.note.ghost,
        string: 0,
        fret: 0,
        pitch_curve: pitch_curve(chain, end, swell, glide, t),
    })
}

struct AutoVibrato<'a> {
    t: &'a PerformTuning,
    map: &'a TempoMap,
    /// `(start, end)` of the notes that are not grace notes, sorted by start.
    notes: Vec<(f64, f64)>,
    /// `(start, ring end)` of the notes that let ring lengthens.
    rings: Vec<(f64, f64)>,
}

impl AutoVibrato<'_> {
    /// One held pitch (ties included), long enough, without vibrato, struck alone, and with let
    /// ring making it overlap neither an earlier nor a later note.
    fn applies(&self, chain: &[Span], start: f64, end: f64) -> bool {
        let beats = |sec| self.map.pos_to_beats(self.map.sec_to_pos(sec)).unwrap_or(0.0);
        let alone = |at: f64| self.notes.partition_point(|n| n.0 < at + EPS) - self.notes.partition_point(|n| n.0 < at - EPS) == 1;
        let ringing = self.rings.iter().any(|&(from, until)| from < start - EPS && until > start + EPS);
        let written_end = chain.last().map_or(end, |s| s.end);
        let rings_over = end > written_end + EPS && self.notes.iter().any(|&(s, e)| s > start + EPS && s < end - EPS && e > written_end + EPS);
        !ringing
            && !rings_over
            && chain.iter().all(|s| s.note.grace().is_none() && !s.note.vibrato && s.note.midi == chain[0].note.midi && alone(s.start))
            && beats(end) - beats(start) >= self.t.auto_vibrato_min_beats - EPS
    }
}

/// A vibrato over `[from, to]`, either steady or swelling to its peak and fading out again.
#[derive(Clone, Copy)]
struct Wave {
    from: f64,
    to: f64,
    swell: bool,
}

impl Wave {
    fn semitones(self, t: &PerformTuning, sec: f64) -> f64 {
        // Zero at both ends of the span, so the curve never steps.
        if sec <= self.from || sec >= self.to - EPS {
            return 0.0;
        }
        let along = (sec - self.from) / (self.to - self.from);
        let peak = t.auto_vibrato_peak;
        let depth = if !self.swell {
            1.0
        } else if along < peak {
            along / peak
        } else {
            (1.0 - along) / (1.0 - peak)
        };
        depth * t.vibrato_cents / 100.0 * (TAU * t.vibrato_hz * (sec - self.from)).sin()
    }
}

/// The moves between the chain's pitches, with each note's vibrato added over its own span.
fn pitch_curve(chain: &[Span], end: f64, swell: Option<Wave>, glide: Option<f32>, t: &PerformTuning) -> Vec<(f64, f32)> {
    let base_midi = chain.first().map_or(0, |s| s.note.midi);
    let semis = |s: &Span| f32::from(s.note.midi) - f32::from(base_midi);
    let steps = |from: f64, to: f64| {
        let n = ((to - from) / t.curve_step_sec).ceil().max(1.0) as usize;
        (0..=n).map(move |k| (k as f64 / n as f64, from + (to - from) * k as f64 / n as f64))
    };
    let mut base = Vec::new();
    for pair in chain.windows(2) {
        let (src, dst) = (&pair[0], &pair[1]);
        let (a, b) = (semis(src), semis(dst));
        if a == b {
            continue;
        }
        let to = dst.start;
        let from = src.end.min(to - t.min_ramp_sec).max(to - t.max_ramp_sec).max(src.start);
        if src.note.technique == Some(Technique::Bend) {
            base.extend(steps(from, to).map(|(u, sec)| (sec, a + (b - a) * ((1.0 - (PI * u).cos()) / 2.0) as f32)));
        } else {
            base.extend([(from, a), (to, b)]);
        }
    }
    if let (Some(delta), Some(head)) = (glide.filter(|d| *d != 0.0), chain.first()) {
        let from = (end - t.max_ramp_sec).max(head.start).min(end - t.min_ramp_sec);
        base.extend([(from.max(head.start), 0.0), (end, delta)]);
    }
    let waves: Vec<Wave> = chain
        .iter()
        .enumerate()
        .filter(|(_, s)| s.note.vibrato)
        .map(|(i, s)| {
            let stop = chain.get(i + 1).map_or(end, |next| s.end.min(next.start));
            Wave { from: s.start + t.vibrato_delay_sec, to: stop, swell: false }
        })
        .chain(swell)
        .filter(|w| w.to > w.from)
        .collect();
    if waves.is_empty() {
        return base;
    }
    let mut secs: Vec<f64> = base.iter().map(|p| p.0).collect();
    secs.extend(waves.iter().flat_map(|w| steps(w.from, w.to).map(|s| s.1)));
    secs.sort_by(f64::total_cmp);
    secs.dedup_by(|a, b| (*a - *b).abs() < EPS);
    secs.into_iter()
        .map(|sec| {
            let wave: f64 = waves.iter().map(|w| w.semitones(t, sec)).sum();
            (sec, value_at(&base, sec) + wave as f32)
        })
        .collect()
}

/// A breakpoint curve at `sec` (0 for an empty one).
pub fn value_at(curve: &[(f64, f32)], sec: f64) -> f32 {
    let after = curve.partition_point(|p| p.0 <= sec);
    match (after.checked_sub(1).and_then(|i| curve.get(i)), curve.get(after)) {
        (Some(&(t0, v0)), Some(&(t1, v1))) => v0 + (v1 - v0) * ((sec - t0) / (t1 - t0).max(1e-9)) as f32,
        (Some(&(_, v)), None) | (None, Some(&(_, v))) => v,
        (None, None) => 0.0,
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/core/perform.rs"]
mod tests;
