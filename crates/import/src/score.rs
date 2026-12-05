//! The intermediate both readers fill (the reverse of the export's `Score`) and the one place that turns it into a `Project`.

use std::collections::{HashMap, HashSet};

use fretscribe_core::{
    GraceKind, GraceNote, Legato, LegatoLink, Measure, Note, NoteTimes, Project, TempoMap, Technique, TimePos, TimeSignature, Track, TrackRole, Tuning,
    MAX_BPM, MAX_FRET, MIN_BPM, TICKS_PER_BEAT,
};
use fretscribe_notation::tab::{assign_tabs, presets, TabOptions, BEND_POSITIONS};

use crate::{Bars, Import, ImportError, ImportOptions};

const MAX_MEASURES: usize = 20_000;
const SLIDE_GAP: i64 = TICKS_PER_BEAT;
const LEGATO_GAP: i64 = TICKS_PER_BEAT / 4;

/// One entry per kind of loss, counted.
#[derive(Default)]
pub(crate) struct Warnings(Vec<(&'static str, usize)>);

impl Warnings {
    pub fn add_n(&mut self, text: &'static str, n: usize) {
        if n == 0 {
            return;
        }
        match self.0.iter_mut().find(|w| w.0 == text) {
            Some(w) => w.1 += n,
            None => self.0.push((text, n)),
        }
    }

    fn strings(self) -> Vec<String> {
        self.0.into_iter().map(|(t, n)| format!("{t} ({n})")).collect()
    }
}

#[derive(Clone, Default)]
pub(crate) struct Grace {
    pub legato: bool,
    pub slide: bool,
    pub midi: u8,
    pub place: Option<(u8, u8)>,
    pub dead: bool,
    /// Before the beat (slashed); otherwise on it.
    pub early: bool,
    pub len: i64,
}

/// One written note: `place` is `(string, fret)` with string 0 = lowest and the fret absolute.
#[derive(Clone, Default)]
pub(crate) struct Piece {
    pub start: i64,
    pub len: i64,
    pub midi: u8,
    pub place: Option<(u8, u8)>,
    pub tie_prev: bool,
    pub tie_next: bool,
    pub dead: bool,
    /// `Some(true)`: pinch.
    pub harmonic: Option<bool>,
    pub palm: bool,
    pub ring: bool,
    pub vibrato: bool,
    pub slide_out: bool,
    pub legato_out: bool,
    /// `(position in 0..=BEND_POSITIONS, semitones above the written pitch)`, the first at 0.
    pub bend: Vec<(i64, i32)>,
    pub graces: Vec<Grace>,
}

pub(crate) struct Bar {
    pub sig: TimeSignature,
    pub tempo: Option<f64>,
    pub let_ring: bool,
    /// What the notes and rests of the bar add up to.
    pub len: i64,
    pub pieces: Vec<Piece>,
}

pub(crate) struct Score {
    pub title: String,
    pub artist: String,
    pub name: String,
    pub tuning: Vec<u8>,
    pub capo: u8,
    pub bars: Vec<Bar>,
    pub warn: Warnings,
}

fn sig_ticks(s: TimeSignature) -> i64 {
    (s.beats() * TICKS_PER_BEAT as f64).round() as i64
}

/// The signature whose bar is `ticks` long, with the smallest denominator that fits.
fn sig_of(ticks: i64) -> Option<TimeSignature> {
    [4, 8, 16, 32, 64].into_iter().find_map(|den| {
        let num = ticks * den / (4 * TICKS_PER_BEAT);
        (ticks * den % (4 * TICKS_PER_BEAT) == 0).then_some(TimeSignature::new(u8::try_from(num).ok()?, den as u8)).filter(|s| s.is_valid())
    })
}

struct Merged {
    s: i64,
    e: i64,
    p: Piece,
}

impl Score {
    pub(crate) fn build(mut self, o: &ImportOptions) -> Result<Import, ImportError> {
        if self.bars.len() > MAX_MEASURES {
            return Err(ImportError::Invalid("too many measures".into()));
        }
        if let Some((open, capo)) = o.tuning.as_ref().filter(|(open, capo)| (open, *capo) != (&self.tuning, self.capo)) {
            (self.tuning, self.capo) = (open.clone(), *capo);
            for p in self.bars.iter_mut().flat_map(|b| &mut b.pieces) {
                p.place = None;
                p.graces.iter_mut().for_each(|g| g.place = None);
            }
        }
        if o.bars != Bars::Change {
            for (b, s) in self.bars.iter_mut().zip(o.onto.iter().chain(std::iter::repeat(o.onto.last().unwrap_or(&TimeSignature::COMMON)))).filter(|_| !o.onto.is_empty()) {
                b.sig = *s;
            }
        }
        let mut sigs: Vec<TimeSignature> = self.bars.iter().map(|b| b.sig).collect();
        let (mut origins, mut at, mut unfit) = (Vec::new(), 0, 0);
        for (i, b) in self.bars.iter().enumerate() {
            let decl = sig_ticks(b.sig);
            origins.push(at);
            at += match o.bars {
                Bars::Change if b.len > 0 && b.len != decl => match sig_of(b.len) {
                    Some(s) => {
                        sigs[i] = s;
                        b.len
                    }
                    None => {
                        unfit += 1;
                        decl
                    }
                },
                Bars::Overflow if b.len > 0 => b.len,
                _ => decl,
            };
        }
        self.warn.add_n("Bars whose length could not become a time signature were left as written", unfit);

        // Absolute pieces, ordered; tied pieces merge into one note.
        let mut all: Vec<(i64, i64, Piece)> = Vec::new();
        let mut cut = 0;
        for (b, bar) in self.bars.iter().enumerate() {
            let limit = origins[b] + sig_ticks(bar.sig);
            for p in &bar.pieces {
                let s = origins[b] + p.start;
                let mut e = s + p.len;
                if o.bars == Bars::Truncate {
                    if s >= limit {
                        cut += 1;
                        continue;
                    }
                    if e > limit {
                        e = limit;
                        cut += 1;
                    }
                }
                all.push((s, e.max(s + 1), p.clone()));
            }
        }
        self.warn.add_n("Notes cut or dropped at the end of their bar", cut);
        all.sort_by_key(|(s, _, p)| (*s, p.place.map_or(u8::MAX, |x| x.0), p.midi));
        let mut merged: Vec<Merged> = Vec::new();
        let mut open: HashMap<(u8, Option<u8>), usize> = HashMap::new();
        let mut lone = 0;
        for (s, e, p) in all {
            let key = (p.midi, p.place.map(|x| x.0));
            if p.tie_prev {
                // A tied note without a string of its own continues whichever note of that pitch is open.
                let key = if p.place.is_none() { open.keys().copied().find(|k| k.0 == p.midi).unwrap_or(key) } else { key };
                if let Some(&i) = open.get(&key) {
                    let m = &mut merged[i];
                    m.e = e;
                    (m.p.tie_next, m.p.slide_out, m.p.legato_out) = (p.tie_next, p.slide_out, p.legato_out);
                    m.p.ring &= p.ring;
                    if !p.tie_next {
                        open.remove(&key);
                    }
                    continue;
                }
                lone += 1;
            }
            if p.tie_next {
                open.insert(key, merged.len());
            }
            merged.push(Merged { s, e, p });
        }
        self.warn.add_n("Ties without a first note were kept as plain notes", lone);

        // The measure grid: the signatures per bar, then the last one repeated until it covers the notes.
        let end = merged.iter().map(|m| m.e).max().unwrap_or(0);
        if sigs.is_empty() {
            sigs.push(TimeSignature::COMMON);
        }
        let mut starts = vec![0];
        let mut k = 0;
        while k < sigs.len() || *starts.last().unwrap() < end {
            if k >= sigs.len() {
                sigs.push(*sigs.last().unwrap());
            }
            if sigs.len() > MAX_MEASURES {
                return Err(ImportError::Invalid("too many measures".into()));
            }
            starts.push(starts[k] + sig_ticks(sigs[k]));
            k += 1;
        }
        let measures: Vec<u64> = (1..=sigs.len() as u64).collect();
        let pos = |t: i64| {
            let k = starts[..sigs.len()].partition_point(|&s| s <= t).saturating_sub(1);
            TimePos::new(measures[k], t - starts[k])
        };

        let mut notes: Vec<Note> = Vec::new();
        let mut heads: Vec<(usize, i64)> = Vec::new();
        let mut tails: Vec<(usize, bool, bool)> = Vec::new();
        let mut palm: HashSet<usize> = HashSet::new();
        let (mut conflicts, mut graces) = (0, Vec::new());
        for m in &merged {
            let p = &m.p;
            let blocked = p.dead || p.harmonic.is_some();
            let mut steps: Vec<(i64, i32)> = if blocked { Vec::new() } else { p.bend.clone() };
            steps.retain({
                let mut last = -1;
                move |&(pos, _)| {
                    let at = 0.max(pos);
                    let keep = at > last;
                    last = last.max(at);
                    keep
                }
            });
            if steps.is_empty() {
                steps.push((0, 0));
            }
            let first = notes.len();
            let total = m.e - m.s;
            // A chain is written on one fret, its lowest note's.
            let lowest = steps.iter().map(|s| s.1).min().unwrap_or(0);
            for (k, &(bp, semis)) in steps.iter().enumerate() {
                let s = m.s + total * bp / BEND_POSITIONS;
                let e = steps.get(k + 1).map_or(m.e, |n| m.s + total * n.0 / BEND_POSITIONS);
                if e <= s && k > 0 {
                    continue;
                }
                let midi = (i32::from(p.midi) + semis).clamp(0, 127) as u8;
                let mut n = Note::new(notes.len() as u64 + 1, midi, pos(s), pos(e.max(s + 1)));
                n.string_fret = p.place.and_then(|(st, f)| u8::try_from(i32::from(f) + lowest).ok().filter(|&f| f <= MAX_FRET && f >= self.capo).map(|f| (st, f)));
                n.locked_fret = n.string_fret.is_some();
                if let (true, Some((st, f))) = (p.dead, n.string_fret) {
                    // A dead note has no pitch of its own: it sounds as its string and fret do.
                    n.midi = self.tuning[usize::from(st)].saturating_add(f);
                }
                if k == 0 {
                    n.technique = if p.dead { Some(Technique::Dead) } else { p.harmonic.map(|pinch| if pinch { Technique::PinchHarmonic } else { Technique::Harmonic }) };
                    n.vibrato = p.vibrato && !p.dead;
                }
                if let Some(prev) = notes.len().checked_sub(1).filter(|&i| i >= first) {
                    notes[prev].link_to = Some(n.id);
                    notes[prev].technique = Some(Technique::Bend);
                    notes[prev].end = n.start;
                }
                notes.push(n);
            }
            let (head, tail) = (first, notes.len() - 1);
            if p.palm {
                palm.insert(tail);
            }
            heads.push((head, m.s));
            tails.push((tail, p.slide_out, p.legato_out));
            graces.push((head, m.s, m.e, p.graces.clone()));
        }

        // Graces: before the beat they end where the next starts (the last at the main note), on the beat they all start with it and end one after another.
        for (head, s, e, gs) in graces {
            let (main, mut before) = (notes[head].id, s);
            let make = |g: &Grace, a: i64, b: i64, id: u64| {
                let mut n = Note::new(id, g.midi, pos(a), pos(b));
                n.string_fret = g.place;
                n.locked_fret = g.place.is_some();
                n.technique = g.dead.then_some(Technique::Dead);
                n.grace_of = Some(GraceNote { main, kind: if g.early { GraceKind::Acciaccatura } else { GraceKind::Appoggiatura } });
                n
            };
            // A grace note goes on to the main note: a hammer-on or pull-off always, a slide too.
            let link = |g: &Grace, notes: &mut Vec<Note>| {
                let from = notes.len() - 1;
                if g.legato && notes[head].legato.is_none() {
                    let kind = if notes[head].midi > notes[from].midi { Legato::HammerOn } else { Legato::PullOff };
                    notes[head].legato = Some(LegatoLink { kind, from: notes[from].id });
                } else if g.slide && notes[from].technique.is_none() {
                    (notes[from].technique, notes[from].link_to) = (Some(Technique::Slide), Some(notes[head].id));
                }
            };
            for g in gs.iter().filter(|g| g.early).rev() {
                let (a, id) = (before - g.len.max(1), notes.len() as u64 + 1);
                notes.push(make(g, a, before, id));
                link(g, &mut notes);
                before = a;
            }
            let mut t = s;
            for g in gs.iter().filter(|g| !g.early) {
                t = (t + g.len.max(1)).min(e.max(s + 1));
                let id = notes.len() as u64 + 1;
                notes.push(make(g, s, t, id));
                link(g, &mut notes);
            }
        }

        // Slides and legato: a link to the next note, on the same string when both have one.
        let (mut used, mut dropped): (HashSet<usize>, usize) = (HashSet::new(), 0);
        let mut by_start = heads.clone();
        by_start.sort_by_key(|h| h.1);
        for &(a, slide, legato) in &tails {
            for (is_slide, wanted) in [(true, slide), (false, legato)] {
                if !wanted {
                    continue;
                }
                let a_end = starts_of(&notes[a], &starts).1;
                let gap = if is_slide { SLIDE_GAP } else { LEGATO_GAP };
                let target = by_start.iter().map(|h| h.0).find(|&b| {
                    let b_start = starts_of(&notes[b], &starts).0;
                    b != a && !used.contains(&b) && b_start >= a_end - 1 && b_start - a_end <= gap && same_string(&notes[a], &notes[b]) && notes[a].midi != notes[b].midi
                });
                let ok = target.is_some_and(|b| {
                    let blocked = notes[a].technique.is_some_and(Technique::blocks_links) || notes[b].technique.is_some_and(Technique::blocks_links);
                    let free = if is_slide { notes[a].technique.is_none() } else { notes[b].legato.is_none() };
                    !blocked && free && starts_of(&notes[b], &starts).0 > starts_of(&notes[a], &starts).0
                });
                let Some(b) = target.filter(|_| ok) else {
                    dropped += 1;
                    continue;
                };
                used.insert(b);
                if is_slide {
                    let id = notes[b].id;
                    notes[a].link_to = Some(id);
                    notes[a].technique = Some(Technique::Slide);
                    notes[a].end = notes[b].start;
                } else {
                    let kind = if notes[b].midi > notes[a].midi { Legato::HammerOn } else { Legato::PullOff };
                    notes[b].legato = Some(LegatoLink { kind, from: notes[a].id });
                }
            }
        }
        self.warn.add_n("Slides and hammer-ons/pull-offs without a following note were dropped", dropped);
        for &i in &palm {
            if notes[i].technique.is_none() {
                notes[i].technique = Some(Technique::PalmMute);
            } else {
                conflicts += 1;
            }
        }
        self.warn.add_n("Palm mutes on a note that has another technique were dropped", conflicts);

        let mut tempo = 120.0;
        let mut ms: Vec<Measure> = Vec::new();
        let mut start_sec = 0.0;
        for (k, &sig) in sigs.iter().enumerate() {
            let file = self.bars.get(k).and_then(|b| b.tempo);
            if o.tempo {
                tempo = file.unwrap_or(tempo);
            } else {
                tempo = o.fixed_bpm;
            }
            let bpm = if tempo.is_finite() { tempo.clamp(MIN_BPM, MAX_BPM) } else { 120.0 };
            let mut m = Measure::new(measures[k], start_sec, bpm, sig);
            m.let_ring = self.bars.get(k).is_some_and(|b| b.let_ring || (!b.pieces.is_empty() && b.pieces.iter().all(|p| p.ring)));
            start_sec += m.nominal_duration_sec();
            ms.push(m);
        }

        let tuning = Tuning { name: String::new(), open_strings: self.tuning.clone() };
        let tuning = presets().into_iter().find(|p| p.open_strings == tuning.open_strings).unwrap_or(Tuning { name: "Custom".to_owned(), ..tuning });
        let mut project = Project::new(Track::new(1, if self.name.is_empty() { "Guitar" } else { &self.name }, TrackRole::Guitar), 0.0, 120.0, TimeSignature::COMMON);
        project.next_measure_id = ms.len() as u64 + 1;
        (project.measures, project.notes, project.tuning, project.capo) = (ms, notes, tuning, self.capo);

        let unplaced = project.notes.iter().filter(|n| n.string_fret.is_none()).count();
        if unplaced > 0 {
            let tempo_map = TempoMap::new(&project.measures);
            let times = NoteTimes::build(&project.notes, &tempo_map);
            let none = assign_tabs(&mut project.notes, &times, &project.tuning, project.capo, &TabOptions::default());
            self.warn.add_n("Notes without a string/fret were placed automatically", unplaced - none.len());
            self.warn.add_n("Notes outside the playable range of the tuning have no string/fret", none.len());
        }
        project.validate().map_err(|e| ImportError::Invalid(e.to_string()))?;
        Ok(Import { project, warnings: self.warn.strings(), title: self.title, artist: self.artist })
    }
}

fn same_string(a: &Note, b: &Note) -> bool {
    !matches!((a.string_fret, b.string_fret), (Some((x, _)), Some((y, _))) if x != y)
}

/// Start and end of a note as absolute ticks.
fn starts_of(n: &Note, starts: &[i64]) -> (i64, i64) {
    let abs = |p: TimePos| starts[(p.measure - 1) as usize] + p.tick;
    (abs(n.start), abs(n.end))
}
