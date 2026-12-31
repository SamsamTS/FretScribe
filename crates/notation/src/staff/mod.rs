//! Staff layout: the notes and the measure grid become engraving data, with no drawing.
//!
//! Notes are quantised (`quant`, from their length and start, never from the grid), cut where the set of sounding notes changes and at barlines, and
//! each span is split into engraved values (`value`). Rests are derived, never stored: every
//! silence up to the last measure holding notes, and nothing after it. Grace notes take no time and
//! hang on their main note. Horizontal position is TIME: `x_sec` is the note's real start (the
//! snapped time for rests and tied pieces), so the score lines up with the views above it.

mod bends;
mod marks;
mod quant;
mod spell;
#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/notation/staff.rs"]
mod tests;
mod value;

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use fretscribe_core::{GraceKind, Legato, Measure, Note, Technique, TempoMap, TimePos, TimeSignature};

pub use bends::{merge_bends, BendSpan, Merged};
pub use marks::{mark_slides, Mark, Marked, SlideMark};
pub use spell::{spell, Accidental, KeySignature, Spelled};
pub use value::{Base, Duration, TICKS_PER_BEAT};

use value::{main_beat_ticks, split, Context};

const MIDDLE_LINE: i32 = 4;

#[derive(Clone, Debug, PartialEq)]
pub struct StaffOptions {
    pub key: KeySignature,
    /// Strict engraving: a note may only cross a main beat when it starts on one (a syncopated
    /// quarter is written as tied notes). Off: split only what no single value can express.
    pub beat_rule: bool,
    /// Guitar music is written an octave above its sound (treble clef with an 8 below).
    pub guitar_octave: bool,
    /// A bend's landing note is merged into the bending note, which carries the span (the staff shows one note).
    pub merge_bends: bool,
}

impl Default for StaffOptions {
    fn default() -> Self {
        Self { key: KeySignature::default(), beat_rule: true, guitar_octave: true, merge_bends: true }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StaffNote {
    pub id: u64,
    pub midi: u8,
    pub step: i32,
    pub accidental: Option<Accidental>,
    pub tie_next: bool,
    /// Notehead on the other side of the stem (second in a chord).
    pub displaced: bool,
    pub technique: Option<Technique>,
    pub vibrato: bool,
    pub ghost: bool,
    /// Semitones of the pre-bend it starts with (0: none); its grace note is not a mark.
    pub pre_bend: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GraceMark {
    pub dead: bool,
    pub ghost: bool,
    pub id: u64,
    pub midi: u8,
    pub step: i32,
    pub accidental: Option<Accidental>,
    pub slashed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StaffEvent {
    pub measure: usize,
    pub beat_pos: f64,
    pub duration_beats: f64,
    pub duration: Duration,
    pub rest: bool,
    pub whole_measure: bool,
    /// Lowest first.
    pub notes: Vec<StaffNote>,
    /// In time order, before the notes.
    pub graces: Vec<GraceMark>,
    pub x_sec: f64,
    pub x_end_sec: f64,
    pub stem_up: bool,
    pub beam: Option<usize>,
    /// A brush stroke over this chord (`StrokeDown` or `StrokeUp`).
    pub arpeggio: Option<GraceKind>,
}

/// Consecutive flagged events inside one main beat.
#[derive(Clone, Debug, PartialEq)]
pub struct Beam {
    pub events: Vec<usize>,
    pub stem_up: bool,
}

/// A bracketed group of three: the events of one triplet quarter-note window.
#[derive(Clone, Debug, PartialEq)]
pub struct Tuplet {
    pub events: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    HammerOn,
    PullOff,
    Slide,
    ShiftSlide,
    Bend,
    /// Two notes of one pitch tied by a link.
    Tied,
}

impl LinkKind {
    pub fn is_slide(self) -> bool {
        matches!(self, Self::Slide | Self::ShiftSlide)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StaffLink {
    pub from: u64,
    pub to: u64,
    pub kind: LinkKind,
    /// Bend amount ("1/2", "full", ...), only for upward bends.
    pub label: Option<String>,
}

/// Where a note is drawn: its first and last event, and its place in the first one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoteRef {
    pub first: usize,
    pub last: usize,
    pub grace: bool,
    pub index: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MeasureLayout {
    pub index: usize,
    pub id: u64,
    pub start_sec: f64,
    /// The next measure's start, or the nominal end for the last one.
    pub end_sec: f64,
    pub let_ring: bool,
    pub time_sig: TimeSignature,
    /// First measure, or the signature changed.
    pub show_time_sig: bool,
    /// At or before the last measure that holds notes.
    pub has_content: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StaffLayout {
    pub key: KeySignature,
    /// Clef with the 8 beneath.
    pub guitar_octave: bool,
    pub measures: Vec<MeasureLayout>,
    pub events: Vec<StaffEvent>,
    pub beams: Vec<Beam>,
    pub tuplets: Vec<Tuplet>,
    pub links: Vec<StaffLink>,
    /// Slide marks of the real notes (by id), for the dead notes that were left out.
    pub marks_in: HashMap<u64, Mark>,
    pub marks_out: HashMap<u64, Mark>,
    /// The bends whose landing note was merged into the bending note (by its id).
    pub bends: HashMap<u64, BendSpan>,
    refs: HashMap<u64, NoteRef>,
}

impl StaffLayout {
    pub fn note_ref(&self, id: u64) -> Option<NoteRef> {
        self.refs.get(&id).copied()
    }
}

/// Horizontal extent of consecutive events holding a technique.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TechniqueRun {
    pub first_sec: f64,
    pub last_sec: f64,
    pub end_sec: f64,
}

/// Runs of consecutive events with a note that `holds` the mark; a rest or an event without one ends a run.
pub fn technique_runs(layout: &StaffLayout, holds: impl Fn(&StaffNote) -> bool) -> Vec<TechniqueRun> {
    let mut runs: Vec<TechniqueRun> = Vec::new();
    let mut open = false;
    for e in &layout.events {
        if e.rest || !e.notes.iter().any(&holds) {
            open = false;
            continue;
        }
        match runs.last_mut().filter(|_| open) {
            Some(r) => (r.last_sec, r.end_sec) = (e.x_sec, e.x_end_sec),
            None => runs.push(TechniqueRun { first_sec: e.x_sec, last_sec: e.x_sec, end_sec: e.x_end_sec }),
        }
        open = true;
    }
    runs
}

pub fn bend_label(semitones: i32) -> Option<String> {
    match semitones {
        ..=0 => None,
        1 => Some("1/2".to_owned()),
        2 => Some("full".to_owned()),
        n if n % 2 == 0 => Some((n / 2).to_string()),
        n => Some(format!("{} 1/2", n / 2)),
    }
}

pub fn layout(notes: &[Note], measures: &[Measure], opts: &StaffOptions) -> StaffLayout {
    let mut out = StaffLayout { key: opts.key, guitar_octave: opts.guitar_octave, ..Default::default() };
    if measures.is_empty() {
        return out;
    }
    let marked = mark_slides(notes);
    (out.marks_in, out.marks_out) = (marked.into, marked.out);
    let tempo = TempoMap::new(measures);
    let merged = if opts.merge_bends { merge_bends(&marked.notes, &tempo, bend_label) } else { Merged { notes: Cow::Borrowed(&*marked.notes), spans: HashMap::new() } };
    out.bends = merged.spans;
    let notes = &*merged.notes;
    let strokes = fretscribe_core::stroke_info(notes, measures);
    let notes = &*fretscribe_core::collapse_strokes(notes, measures);
    // A tie that touches a bend (merged or not), or changes the pitch, is kept as its own beats: its notes are not one sustained note.
    let by_id: HashMap<u64, &Note> = notes.iter().map(|n| (n.id, n)).collect();
    let bent: HashSet<u64> = notes.iter().filter(|n| n.technique == Some(Technique::Bend)).flat_map(|n| [Some(n.id), n.link_to]).flatten().collect();
    let apart: HashSet<u64> = notes
        .iter()
        .filter(|a| a.technique == Some(Technique::Tie))
        .filter(|a| a.link_to.and_then(|to| by_id.get(&to)).is_some_and(|b| a.midi != b.midi || [a.id, b.id].iter().any(|id| bent.contains(id) || out.bends.contains_key(id))))
        .map(|a| a.id)
        .collect();
    let q = quant::quantise(notes, &tempo, &apart);
    let measure_of = |tick: i64| q.bounds[..measures.len()].partition_point(|&b| b <= tick).saturating_sub(1);
    let tick_sec = |tick: i64| {
        let m = measure_of(tick);
        tempo.pos_to_sec(TimePos::new(measures[m].id, tick - q.bounds[m]))
    };

    let last = q.notes.iter().map(|n| measure_of(n.e - 1)).max();
    let content = last.map_or(0, |m| m + 1);
    let mut cuts: Vec<i64> = q.bounds[..=content].to_vec();
    let end = q.bounds[content];
    cuts.extend(q.notes.iter().flat_map(|n| [n.s, n.e.min(end)]));
    cuts.sort_unstable();
    cuts.dedup();

    let mut tied: HashSet<u64> = HashSet::new();
    let mut carried: Vec<Vec<bool>> = Vec::new();
    // Sweep: `active` holds (in `q.notes` order) the notes covering the current window.
    let mut by_start: Vec<usize> = (0..q.notes.len()).collect();
    by_start.sort_by_key(|&i| q.notes[i].s);
    let (mut next_start, mut active_idx): (usize, Vec<usize>) = (0, Vec::new());
    for pair in cuts.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let m = measure_of(a);
        while next_start < by_start.len() && q.notes[by_start[next_start]].s <= a {
            active_idx.push(by_start[next_start]);
            next_start += 1;
        }
        active_idx.retain(|&i| q.notes[i].e >= b);
        active_idx.sort_unstable();
        let active: Vec<_> = active_idx.iter().map(|&i| &q.notes[i]).collect();
        let sig = measures[m].time_sig;
        let ctx = Context { beat_rule: opts.beat_rule, beat: main_beat_ticks(sig), half: (q.bounds[m + 1] - q.bounds[m]) / 2, triplet: &q.triplet[m] };
        let whole = active.is_empty() && a == q.bounds[m] && b == q.bounds[m + 1];
        let pieces = if whole { vec![(0, Duration::WHOLE)] } else { split(&ctx, a - q.bounds[m], b - q.bounds[m], active.is_empty()) };
        let count = pieces.len();
        let actual = active.iter().filter(|n| n.s == a).map(|n| n.actual_sec).fold(f64::INFINITY, f64::min);
        for (k, (rel, duration)) in pieces.into_iter().enumerate() {
            let (ps, pe) = if whole { (a, b) } else { (q.bounds[m] + rel, q.bounds[m] + rel + duration.ticks()) };
            let notes: Vec<StaffNote> = active
                .iter()
                .map(|n| StaffNote {
                    id: n.id,
                    midi: n.midi,
                    step: 0,
                    accidental: None,
                    tie_next: k + 1 < count || n.e > b,
                    displaced: false,
                    technique: n.technique,
                    vibrato: n.vibrato,
                    ghost: n.ghost,
                    pre_bend: 0,
                })
                .collect();
            carried.push(notes.iter().map(|n| tied.contains(&n.id)).collect());
            tied = notes.iter().filter(|n| n.tie_next).map(|n| n.id).collect();
            out.events.push(StaffEvent {
                measure: m,
                beat_pos: (ps - q.bounds[m]) as f64 / TICKS_PER_BEAT as f64,
                duration_beats: if whole { (b - a) as f64 / TICKS_PER_BEAT as f64 } else { duration.beats() },
                duration,
                rest: active.is_empty(),
                whole_measure: whole,
                notes,
                graces: Vec::new(),
                x_sec: if k == 0 && actual.is_finite() { actual } else { tick_sec(ps) },
                x_end_sec: tick_sec(pe),
                stem_up: true,
                beam: None,
                arpeggio: None,
            });
        }
    }

    spell_pass(&mut out, &carried, notes, &tempo, opts);
    stems(&mut out);
    group(&mut out, &q.triplet, &measures.iter().map(|m| main_beat_ticks(m.time_sig)).collect::<Vec<_>>());
    index_notes(&mut out);
    for &(follower, leader) in &q.aliases {
        if let Some(r) = out.refs.get(&leader).copied() {
            out.refs.insert(follower, r);
        }
    }
    links(&mut out, notes);
    for (id, (_, g)) in &strokes {
        if let Some(r) = out.refs.get(id).copied() {
            out.events[r.first].arpeggio = Some(g.kind);
        }
    }

    out.measures = measures
        .iter()
        .enumerate()
        .map(|(i, m)| MeasureLayout {
            index: i,
            id: m.id,
            start_sec: m.start_sec,
            end_sec: measures.get(i + 1).map_or(m.start_sec + m.nominal_duration_sec(), |next| next.start_sec),
            let_ring: m.let_ring,
            time_sig: m.time_sig,
            show_time_sig: i == 0 || measures[i - 1].time_sig != m.time_sig,
            has_content: i < content,
        })
        .collect();
    out
}

/// Spells every note and grace note, deciding where accidentals show: once per measure and staff
/// position, naturals when needed, never again on the continuation of a tied note.
fn spell_pass(out: &mut StaffLayout, carried: &[Vec<bool>], notes: &[Note], tempo: &TempoMap, opts: &StaffOptions) {
    let shift = if opts.guitar_octave { 12 } else { 0 };
    let mut graces: HashMap<u64, Vec<&Note>> = HashMap::new();
    let mut pre_bends: HashMap<u64, i32> = HashMap::new();
    for n in notes {
        match n.grace_of {
            Some(g) if g.kind == GraceKind::PreBend => {
                let main = notes.iter().find(|m| m.id == g.main).map_or(n.midi, |m| m.midi);
                pre_bends.insert(g.main, i32::from(main) - i32::from(n.midi));
            }
            Some(g) => graces.entry(g.main).or_default().push(n),
            None => {}
        }
    }
    let times = fretscribe_core::NoteTimes::build(notes, tempo);
    let mut seen: HashSet<u64> = HashSet::new();
    let mut state: HashMap<i32, i8> = HashMap::new();
    let mut measure = usize::MAX;
    let mark = |state: &mut HashMap<i32, i8>, midi: u8, quiet: bool| {
        let s = spell(i32::from(midi) + shift, opts.key);
        let known = state.get(&s.step()).copied().unwrap_or_else(|| opts.key.accidental(s.letter));
        state.insert(s.step(), s.alter);
        (s.step(), (s.alter != known && !quiet).then(|| Accidental::from_alter(s.alter)))
    };
    for (i, e) in out.events.iter_mut().enumerate() {
        if e.measure != measure {
            measure = e.measure;
            state.clear();
        }
        for (k, n) in e.notes.iter_mut().enumerate() {
            if !carried[i][k] {
                n.pre_bend = pre_bends.get(&n.id).copied().unwrap_or(0);
            }
            if !carried[i][k] && seen.insert(n.id) {
                let mut list = graces.remove(&n.id).unwrap_or_default();
                list.sort_by(|a, b| times.start_sec(a.id).partial_cmp(&times.start_sec(b.id)).unwrap_or(std::cmp::Ordering::Equal));
                for g in list {
                    let (step, accidental) = mark(&mut state, g.midi, false);
                    let slashed = g.grace_of.is_some_and(|g| g.kind == GraceKind::Acciaccatura);
                    e.graces.push(GraceMark { id: g.id, midi: g.midi, step, accidental, slashed, dead: g.technique == Some(Technique::Dead), ghost: g.ghost });
                }
            }
        }
        for (k, n) in e.notes.iter_mut().enumerate() {
            (n.step, n.accidental) = mark(&mut state, n.midi, carried[i][k]);
        }
    }
}

fn stem_down(steps: impl Iterator<Item = i32>) -> bool {
    steps.max_by_key(|&s| ((s - MIDDLE_LINE).abs(), s)).is_some_and(|s| s >= MIDDLE_LINE)
}

fn stems(out: &mut StaffLayout) {
    for e in out.events.iter_mut().filter(|e| !e.rest) {
        e.stem_up = !stem_down(e.notes.iter().map(|n| n.step));
        let ordered: Vec<usize> = if e.stem_up { (0..e.notes.len()).collect() } else { (0..e.notes.len()).rev().collect() };
        let mut previous: Option<(i32, bool)> = None;
        for k in ordered {
            let step = e.notes[k].step;
            let displaced = previous.is_some_and(|(p, d)| (step - p).abs() <= 1 && !d);
            e.notes[k].displaced = displaced;
            previous = Some((step, displaced));
        }
    }
}

/// Beams (flagged events of one main beat) and triplet brackets (one quarter-note window).
fn group(out: &mut StaffLayout, triplet: &[Vec<bool>], beats: &[i64]) {
    let beam_key = |e: &StaffEvent| {
        let tick = (e.beat_pos * TICKS_PER_BEAT as f64).round() as i64;
        (e.measure, tick / beats[e.measure])
    };
    let mut run: Vec<usize> = Vec::new();
    let flush = |out: &mut StaffLayout, run: &mut Vec<usize>| {
        if run.len() > 1 {
            let down = stem_down(run.iter().filter_map(|&i| out.events[i].notes.iter().map(|n| n.step).max_by_key(|&s| ((s - MIDDLE_LINE).abs(), s))));
            for &i in run.iter() {
                out.events[i].stem_up = !down;
                out.events[i].beam = Some(out.beams.len());
            }
            out.beams.push(Beam { events: std::mem::take(run), stem_up: !down });
        }
        run.clear();
    };
    for i in 0..out.events.len() {
        let e = &out.events[i];
        let joins = !e.rest && e.duration.base.flags() > 0 && run.last().is_none_or(|&p| beam_key(&out.events[p]) == beam_key(e));
        if !joins {
            flush(out, &mut run);
        }
        if !out.events[i].rest && out.events[i].duration.base.flags() > 0 {
            run.push(i);
        }
    }
    flush(out, &mut run);

    let mut current: Option<((usize, usize), Vec<usize>)> = None;
    for (i, e) in out.events.iter().enumerate() {
        let key = (e.measure, e.beat_pos.floor() as usize);
        let is_triplet = e.duration.triplet && triplet[e.measure].get(key.1).copied().unwrap_or(false);
        match (&mut current, is_triplet) {
            (Some((k, list)), true) if *k == key => list.push(i),
            _ => {
                if let Some((_, events)) = current.take() {
                    out.tuplets.push(Tuplet { events });
                }
                current = is_triplet.then(|| (key, vec![i]));
            }
        }
    }
    if let Some((_, events)) = current {
        out.tuplets.push(Tuplet { events });
    }
}

fn index_notes(out: &mut StaffLayout) {
    for (i, e) in out.events.iter().enumerate() {
        let entries = e.notes.iter().enumerate().map(|(k, n)| (n.id, false, k)).chain(e.graces.iter().enumerate().map(|(k, g)| (g.id, true, k)));
        for (id, grace, index) in entries {
            out.refs.entry(id).and_modify(|r| r.last = i).or_insert(NoteRef { first: i, last: i, grace, index });
        }
    }
}

fn links(out: &mut StaffLayout, notes: &[Note]) {
    let by_id: HashMap<u64, &Note> = notes.iter().map(|n| (n.id, n)).collect();
    let mut found = Vec::new();
    for n in notes {
        if let Some(to) = n.link_to.and_then(|id| by_id.get(&id)) {
            let up = i32::from(to.midi) - i32::from(n.midi);
            let bend = n.technique == Some(Technique::Bend);
            found.push(StaffLink {
                from: n.id,
                to: to.id,
                kind: match n.technique {
                    Some(Technique::Bend) => LinkKind::Bend,
                    Some(Technique::ShiftSlide) => LinkKind::ShiftSlide,
                    Some(Technique::Tie) => LinkKind::Tied,
                    _ => LinkKind::Slide,
                },
                label: bend.then(|| bend_label(up)).flatten(),
            });
        }
        if let Some(l) = n.legato {
            let kind = if l.kind == Legato::HammerOn { LinkKind::HammerOn } else { LinkKind::PullOff };
            found.push(StaffLink { from: l.from, to: n.id, kind, label: None });
        }
    }
    out.links = found.into_iter().filter(|l| out.refs.contains_key(&l.from) && out.refs.contains_key(&l.to)).collect();
}
