//! The intermediate both readers fill (the reverse of the export's `Score`) and the one place that turns it into a `Project`.

use std::collections::{HashMap, HashSet};

use fretscribe_core::{
    GraceKind, GraceNote, Legato, LegatoLink, Measure, Note, NoteTimes, Project, Technique, TempoMap, TimePos, TimeSignature, Track, TrackRole, Tuning, MAX_BPM, MAX_FRET, MIN_BPM, TICKS_PER_BEAT,
};
use fretscribe_notation::tab::{assign_tabs, presets, TabOptions, BEND_POSITIONS};

use crate::{Bars, Import, ImportError, ImportOptions};

pub(crate) const MAX_MEASURES: usize = 20_000;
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
    pub ghost: bool,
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
    pub ghost: bool,
    /// `Some(true)`: pinch.
    pub harmonic: Option<bool>,
    pub palm: bool,
    pub ring: bool,
    pub vibrato: bool,
    /// `Tap`, `Slap` or `Pop`.
    pub slap: Option<Technique>,
    /// `Slide` (legato) or `ShiftSlide`.
    pub slide_out: Option<Technique>,
    pub legato_out: bool,
    /// `(position in 0..=BEND_POSITIONS, semitones above the written pitch)`, the first at 0.
    pub bend: Vec<(i64, i32)>,
    /// Guitar Pro: the first and last level of the piece's graph, in quarter tones. A piece with one has a graph of its own
    /// (each tied beat does) instead of positions spanning the whole tied chain.
    pub bend_ends: Option<(i32, i32)>,
    pub graces: Vec<Grace>,
    /// A brush stroke over the chord this note belongs to: `Some(true)` up.
    pub stroke: Option<bool>,
}

#[derive(Clone)]
pub(crate) struct Bar {
    /// Repeat marks of the file: an opening bar, the plays of a closing one (0 = none), the passes of an ending (bit 0 = the first; 0 = all).
    pub open: bool,
    pub close: u8,
    pub ending: u8,
    pub sig: TimeSignature,
    pub tempo: Option<f64>,
    pub let_ring: bool,
    /// What the notes and rests of the bar add up to.
    pub len: i64,
    pub pieces: Vec<Piece>,
}

/// A chord name of the file, at `at` ticks into bar `bar`.
pub(crate) struct ChordName {
    pub bar: usize,
    pub at: i64,
    pub name: String,
}

pub(crate) struct Score {
    pub chords: Vec<ChordName>,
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
    /// Bend steps as `(tick, semitones)`; used once ties were merged: every tied piece has a graph of its own.
    steps: Vec<(i64, i32)>,
    tied: bool,
    level: i32,
    pending: Option<i32>,
}

impl Merged {
    /// A note with a bend link bends over its whole length into the next note's level, so a piece whose graph ends elsewhere than
    /// it starts only reaches that level where the next piece begins.
    fn feed(&mut self, at: i64, end: i64, piece: &Piece) {
        let ends = piece.bend_ends;
        let semis = |q: i32| (f64::from(q) / 2.0).round() as i32;
        if let Some(target) = self.pending.take() {
            // A long note bends through levels in between, which are never whole semitones.
            if let Some((_, v1)) = ends.filter(|&(v0, v1)| v0 == target && target % 2 != 0 && (v1 - v0).signum() == (target - self.level).signum()) {
                self.pending = Some(v1);
                return;
            }
            self.steps.push((at, semis(target)));
            self.level = target;
        }
        let (v0, v1) = ends.unwrap_or((self.level, self.level));
        if v0 != self.level {
            self.steps.push((at, semis(v0)));
            self.level = v0;
        }
        // A bend note that follows a hold on its level is a note of its own.
        if v1 != v0 && at > self.s && self.steps.last().is_none_or(|l| l.0 != at) {
            self.steps.push((at, semis(v0)));
        }
        self.pending = Some(v1).filter(|&v| v != v0);
        // Guitar Pro 7 writes where a move ends: the last piece's, if inside it, is over there. (An earlier piece's is only reached at the next piece.)
        if let (Some(t), Some(&(pos, _)), false) = (self.pending, piece.bend.last().filter(|b| (1..BEND_POSITIONS).contains(&b.0)), piece.tie_next) {
            self.steps.push((at + (end - at) * pos / BEND_POSITIONS, semis(t)));
            (self.level, self.pending) = (t, None);
        }
    }
}

/// Measure `k` (from 0) has the id `k + 1`; `starts` has one entry more than there are measures.
struct Grid {
    starts: Vec<i64>,
}

impl Grid {
    /// The signatures per bar, then the last one repeated until the grid covers `end`.
    fn new(sigs: &mut Vec<TimeSignature>, end: i64) -> Result<Self, ImportError> {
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
                return Err(ImportError("too many measures".into()));
            }
            starts.push(starts[k] + sig_ticks(sigs[k]));
            k += 1;
        }
        Ok(Self { starts })
    }

    fn pos(&self, t: i64) -> TimePos {
        let k = self.starts[..self.starts.len() - 1].partition_point(|&s| s <= t).saturating_sub(1);
        TimePos::new(k as u64 + 1, t - self.starts[k])
    }

    /// Start and end of a note as absolute ticks.
    fn span(&self, n: &Note) -> (i64, i64) {
        let abs = |p: TimePos| self.starts[(p.measure - 1) as usize] + p.tick;
        (abs(n.start), abs(n.end))
    }
}

/// The notes built so far, and what is left to do with them.
#[derive(Default)]
struct Built {
    notes: Vec<Note>,
    /// First note of each piece, with the piece's start.
    heads: Vec<(usize, i64)>,
    /// Last note of each piece, and whether it slides / hammers on to the next.
    tails: Vec<(usize, Option<Technique>, bool)>,
    palm: Vec<usize>,
    /// Head, start, end and grace notes of each piece.
    graces: Vec<(usize, i64, i64, Vec<Grace>)>,
    /// Head, start, end and fretted (written) note of each piece that starts already bent.
    pre_bends: Vec<PreBend>,
    /// First note index, start and direction of each piece under a brush stroke.
    strokes: Vec<(usize, i64, bool)>,
}

/// Tied pieces become one note.
fn merge_ties(all: Vec<(i64, i64, Piece)>, warn: &mut Warnings) -> Vec<Merged> {
    let mut merged: Vec<Merged> = Vec::new();
    let mut open: HashMap<(u8, Option<u8>), usize> = HashMap::new();
    let mut lone = 0;
    for (s, e, p) in all {
        let key = (p.midi, p.place.map(|x| x.0));
        if p.tie_prev {
            // A tied note without a string of its own continues whichever note of that pitch is open.
            let key = if p.place.is_none() { open.keys().copied().filter(|k| k.0 == p.midi).min().unwrap_or(key) } else { key };
            if let Some(&i) = open.get(&key) {
                let m = &mut merged[i];
                m.feed(s, e, &p);
                m.tied = true;
                m.p.bend_ends = m.p.bend_ends.or(p.bend_ends);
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
        let mut m = Merged { s, e, p, steps: Vec::new(), tied: false, level: 0, pending: None };
        m.feed(s, e, &m.p.clone());
        merged.push(m);
    }
    warn.add_n("Ties without a first note were kept as plain notes", lone);
    merged
}

/// Graces: before the beat they end where the next starts (the last at the main note), on the beat they all start with it and end one after another.
fn add_graces(b: &mut Built, grid: &Grid) {
    for (head, s, e, gs) in std::mem::take(&mut b.graces) {
        let notes = &mut b.notes;
        let (main, mut before) = (notes[head].id, s);
        // Each grace note goes on to the main note: a hammer-on or pull-off always, a slide too.
        let add = |notes: &mut Vec<Note>, g: &Grace, a: i64, z: i64| {
            let mut n = Note::new(notes.len() as u64 + 1, g.midi, grid.pos(a), grid.pos(z));
            n.string_fret = g.place;
            n.locked_fret = g.place.is_some();
            n.technique = g.dead.then_some(Technique::Dead);
            n.ghost = g.ghost;
            n.grace_of = Some(GraceNote { main, kind: if g.early { GraceKind::Acciaccatura } else { GraceKind::Appoggiatura }, on_beat: false });
            let id = n.id;
            let (head_midi, from_midi) = (notes[head].midi, n.midi);
            if g.legato && notes[head].legato.is_none() {
                let kind = if head_midi > from_midi { Legato::HammerOn } else { Legato::PullOff };
                notes[head].legato = Some(LegatoLink { kind, from: id });
            } else if g.slide && n.technique.is_none() {
                (n.technique, n.link_to) = (Some(Technique::Slide), Some(main));
            }
            notes.push(n);
        };
        for g in gs.iter().filter(|g| g.early).rev() {
            let a = before - g.len.max(1);
            add(notes, g, a, before);
            before = a;
        }
        let mut t = s;
        for g in gs.iter().filter(|g| !g.early) {
            t = (t + g.len.max(1)).min(e.max(s + 1));
            add(notes, g, s, t);
        }
    }
}

/// A piece that starts bent: its head's index, start and end, and the fretted note's pitch and placement.
struct PreBend {
    head: usize,
    start: i64,
    end: i64,
    midi: u8,
    place: Option<(u8, u8)>,
}

/// The fretted note of each piece that starts bent: a one-tick grace at its start, below the main note.
fn add_pre_bends(b: &mut Built, grid: &Grid) {
    for PreBend { head, start: s, end: e, midi, place } in std::mem::take(&mut b.pre_bends) {
        let mut n = Note::new(b.notes.len() as u64 + 1, midi, grid.pos(s), grid.pos((s + 1).min(e.max(s + 1))));
        n.string_fret = place;
        n.locked_fret = place.is_some();
        n.grace_of = Some(GraceNote { main: b.notes[head].id, kind: GraceKind::PreBend, on_beat: false });
        b.notes.push(n);
    }
}

/// Slides, hammer-ons and pull-offs: a link to the next note, on the same string when both have one; then palm mutes.
fn link_notes(b: &mut Built, grid: &Grid, warn: &mut Warnings) {
    let notes = &mut b.notes;
    let (mut used, mut dropped): (HashSet<usize>, usize) = (HashSet::new(), 0);
    let mut by_start = b.heads.clone();
    by_start.sort_by_key(|h| h.1);
    for &(a, slide, legato) in &b.tails {
        for (is_slide, wanted) in [(true, slide.is_some()), (false, legato)] {
            if !wanted {
                continue;
            }
            let a_end = grid.span(&notes[a]).1;
            let gap = if is_slide { SLIDE_GAP } else { LEGATO_GAP };
            let target = by_start.iter().map(|h| h.0).find(|&n| {
                let n_start = grid.span(&notes[n]).0;
                n != a && !used.contains(&n) && n_start >= a_end - 1 && n_start - a_end <= gap && same_string(&notes[a], &notes[n]) && notes[a].midi != notes[n].midi
            });
            let ok = target.is_some_and(|n| {
                let blocked = notes[a].technique.is_some_and(Technique::blocks_links) || notes[n].technique.is_some_and(Technique::blocks_links);
                let free = if is_slide { notes[a].technique.is_none() } else { notes[n].legato.is_none() };
                !blocked && free && grid.span(&notes[n]).0 > grid.span(&notes[a]).0
            });
            let Some(n) = target.filter(|_| ok) else {
                dropped += 1;
                continue;
            };
            used.insert(n);
            if is_slide {
                let id = notes[n].id;
                notes[a].link_to = Some(id);
                notes[a].technique = slide;
                notes[a].end = notes[n].start;
            } else {
                let kind = if notes[n].midi > notes[a].midi { Legato::HammerOn } else { Legato::PullOff };
                notes[n].legato = Some(LegatoLink { kind, from: notes[a].id });
            }
        }
    }
    warn.add_n("Slides and hammer-ons/pull-offs without a following note were dropped", dropped);
    let mut conflicts = 0;
    for &i in &b.palm {
        if notes[i].technique.is_none() {
            notes[i].technique = Some(Technique::PalmMute);
        } else {
            conflicts += 1;
        }
    }
    warn.add_n("Palm mutes on a note that has another technique were dropped", conflicts);
}

impl Score {
    pub(crate) fn build(mut self, o: &ImportOptions) -> Result<Import, ImportError> {
        if self.bars.len() > MAX_MEASURES {
            return Err(ImportError("too many measures".into()));
        }
        let plan = self.unroll();
        self.fit(o);
        let (mut sigs, origins) = self.origins(o);
        let merged = merge_ties(self.absolute(o, &origins), &mut self.warn);
        let grid = Grid::new(&mut sigs, merged.iter().map(|m| m.e).max().unwrap_or(0))?;
        let mut built = self.chains(&merged, &grid);
        add_graces(&mut built, &grid);
        add_pre_bends(&mut built, &grid);
        link_notes(&mut built, &grid, &mut self.warn);
        let measures = self.measures(&sigs, o);
        let tempo = TempoMap::new(&measures);
        let chords = self.chords.iter().filter(|_| o.chords).filter_map(|c| {
            let at = origins.get(c.bar)? + c.at;
            Some((tempo.pos_to_sec(grid.pos(at)), c.name.clone()))
        });
        let chords: Vec<(f64, String)> = chords.collect();
        let mut import = self.into_import(measures, built.notes, &built.strokes)?;
        let copies = copy_later(&mut import.project, &plan);
        import.project.harmony.chord_edits = chords;
        if !copies && plan.iter().any(|p| p.1 > 0) {
            import.warnings.push("Repeats were written out as measures".into());
        }
        Ok(import)
    }

    /// Lays the bars out in playback order and returns, for each bar of the result, the file bar it came from and its pass (0 outside
    /// repeats). A section is an opening bar (or the start of the piece) up to a closing bar, plus the endings that follow it;
    /// anything else (nested, unclosed, more than 16 plays) stays as written, once, with a warning.
    fn unroll(&mut self) -> Vec<(usize, u8)> {
        let n = self.bars.len();
        let (mut order, mut i, mut unsupported) = (Vec::new(), 0, 0);
        while i < n {
            let Some(o) = (i..n).find(|&k| self.bars[k].open || self.bars[k].close > 0) else {
                order.extend((i..n).map(|k| (k, 0)));
                break;
            };
            let s = if self.bars[o].open { o } else { i };
            let close = (s..n).find(|&k| self.bars[k].close > 0);
            let nested = close.is_none_or(|j| (s + 1..=j).any(|k| self.bars[k].open));
            let plays = close.map_or(0, |j| self.bars[j].close);
            let (Some(j), false, true) = (close, nested, plays <= 16) else {
                unsupported += 1;
                let stop = close.map_or(n, |j| j + 1);
                order.extend((i..stop).map(|k| (k, 0)));
                i = stop;
                continue;
            };
            order.extend((i..s).map(|k| (k, 0)));
            let mut end = j;
            while end + 1 < n && self.bars[end + 1].ending & 1 == 0 && self.bars[end + 1].ending != 0 && !self.bars[end + 1].open && self.bars[end + 1].close == 0 {
                end += 1;
            }
            for p in 1..=plays {
                order.extend((s..=end).filter(|&k| self.bars[k].ending == 0 || self.bars[k].ending >> (p - 1) & 1 == 1).map(|k| (k, p)));
            }
            i = end + 1;
        }
        self.warn.add_n("Repeats that could not be followed were left as written", unsupported);
        let chords = std::mem::take(&mut self.chords);
        self.chords = order.iter().enumerate().flat_map(|(l, &(k, _))| chords.iter().filter(move |c| c.bar == k).map(move |c| ChordName { bar: l, at: c.at, name: c.name.clone() })).collect();
        self.bars = order.iter().map(|&(k, _)| self.bars[k].clone()).collect();
        order
    }

    /// The notes go on the tuning asked for (their strings and frets are dropped when it differs), and on the signatures of the target.
    fn fit(&mut self, o: &ImportOptions) {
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
    }

    /// The signature of each bar, and where each starts.
    fn origins(&mut self, o: &ImportOptions) -> (Vec<TimeSignature>, Vec<i64>) {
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
        (sigs, origins)
    }

    /// Every piece with its absolute start and end, in order.
    fn absolute(&mut self, o: &ImportOptions, origins: &[i64]) -> Vec<(i64, i64, Piece)> {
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
        all
    }

    /// One piece becomes a note, or a chain of notes when it bends.
    fn chains(&self, merged: &[Merged], grid: &Grid) -> Built {
        let mut b = Built::default();
        for m in merged {
            let p = &m.p;
            let blocked = p.dead || p.harmonic.is_some();
            let total = m.e - m.s;
            let mut steps: Vec<(i64, i32)> = if blocked {
                Vec::new()
            } else if m.tied && p.bend_ends.is_some() {
                m.steps.clone()
            } else {
                p.bend.iter().map(|&(pos, semis)| (m.s + total * pos.max(0) / BEND_POSITIONS, semis)).collect()
            };
            steps.retain({
                let mut last = -1;
                move |&(at, _)| {
                    let keep = at > last;
                    last = last.max(at);
                    keep
                }
            });
            if steps.first().is_none_or(|f| f.0 > m.s) {
                steps.insert(0, (m.s, 0));
            }
            let first = b.notes.len();
            // A chain is written on one fret, its lowest note's; one that starts bent is fretted at the written pitch.
            let pre_bent = steps.first().is_some_and(|f| f.0 == m.s && f.1 > 0);
            let lowest = steps.iter().map(|s| s.1).chain(pre_bent.then_some(0)).min().unwrap_or(0);
            for (k, &(s, semis)) in steps.iter().enumerate() {
                let e = steps.get(k + 1).map_or(m.e, |n| n.0);
                if e <= s && k > 0 {
                    continue;
                }
                let midi = (i32::from(p.midi) + semis).clamp(0, 127) as u8;
                let mut n = Note::new(b.notes.len() as u64 + 1, midi, grid.pos(s), grid.pos(e.max(s + 1)));
                n.string_fret = p.place.and_then(|(st, f)| u8::try_from(i32::from(f) + lowest).ok().filter(|&f| f <= MAX_FRET && f >= self.capo).map(|f| (st, f)));
                n.locked_fret = n.string_fret.is_some();
                if let (true, Some((st, f))) = (p.dead, n.string_fret) {
                    // A dead note has no pitch of its own: it sounds as its string and fret do.
                    n.midi = self.tuning[usize::from(st)].saturating_add(f);
                }
                if k == 0 {
                    n.technique = if p.dead { Some(Technique::Dead) } else { p.harmonic.map(|pinch| if pinch { Technique::PinchHarmonic } else { Technique::Harmonic }).or(p.slap) };
                    n.vibrato = p.vibrato && !p.dead;
                    n.ghost = p.ghost;
                }
                if let Some(prev) = b.notes.len().checked_sub(1).filter(|&i| i >= first) {
                    // The same pitch again is the chain going on: a tie, not a bend.
                    let same = b.notes[prev].midi == n.midi;
                    if !same || b.notes[prev].technique.is_none() {
                        b.notes[prev].link_to = Some(n.id);
                        b.notes[prev].technique = Some(if same { Technique::Tie } else { Technique::Bend });
                    }
                    b.notes[prev].end = n.start;
                }
                b.notes.push(n);
            }
            let tail = b.notes.len() - 1;
            if p.palm {
                b.palm.push(tail);
            }
            b.heads.push((first, m.s));
            b.tails.push((tail, p.slide_out, p.legato_out));
            b.graces.push((first, m.s, m.e, p.graces.clone()));
            if pre_bent {
                b.pre_bends.push(PreBend { head: first, start: m.s, end: m.e, midi: p.midi, place: p.place });
            }
            b.strokes.extend(p.stroke.map(|up| (first, m.s, up)));
        }
        b
    }

    /// The tempo of each bar: the file's, or the fixed one.
    fn measures(&self, sigs: &[TimeSignature], o: &ImportOptions) -> Vec<Measure> {
        let mut tempo = 120.0;
        let mut start_sec = 0.0;
        let mut ms = Vec::new();
        for (k, &sig) in sigs.iter().enumerate() {
            let file = self.bars.get(k).and_then(|b| b.tempo);
            tempo = if o.tempo { file.unwrap_or(tempo) } else { o.fixed_bpm };
            let bpm = if tempo.is_finite() { tempo.clamp(MIN_BPM, MAX_BPM) } else { 120.0 };
            let mut m = Measure::new(k as u64 + 1, start_sec, bpm, sig);
            m.let_ring = self.bars.get(k).is_some_and(|b| b.let_ring || (!b.pieces.is_empty() && b.pieces.iter().all(|p| p.ring)));
            start_sec += m.nominal_duration_sec();
            ms.push(m);
        }
        ms
    }

    fn into_import(mut self, measures: Vec<Measure>, notes: Vec<Note>, strokes: &[(usize, i64, bool)]) -> Result<Import, ImportError> {
        let tuning = presets().into_iter().find(|p| p.open_strings == self.tuning).unwrap_or_else(|| Tuning { name: "Custom".to_owned(), open_strings: self.tuning.clone() });
        let mut project = Project::new(Track::new(1, if self.name.is_empty() { "Guitar" } else { &self.name }, TrackRole::Guitar), 0.0, 120.0, TimeSignature::COMMON);
        project.next_measure_id = measures.len() as u64 + 1;
        (project.measures, project.notes, project.tuning, project.capo) = (measures, notes, tuning, self.capo);

        // A chord whose notes all carry a stroke becomes one (the file's speed and timing are not kept).
        let mut chords: Vec<(i64, bool, Vec<u64>)> = Vec::new();
        for &(first, start, up) in strokes {
            match chords.iter_mut().find(|c| c.0 == start && c.1 == up) {
                Some(c) => c.2.push(first as u64 + 1),
                None => chords.push((start, up, vec![first as u64 + 1])),
            }
        }
        let refused = chords.iter().filter(|(_, up, ids)| project.stroke_selection(ids, Some(if *up { GraceKind::StrokeUp } else { GraceKind::StrokeDown })).is_err()).count();
        self.warn.add_n("Brush strokes that could not be built were left as plain chords", refused);
        let unplaced = project.notes.iter().filter(|n| n.string_fret.is_none()).count();
        if unplaced > 0 {
            let tempo_map = TempoMap::new(&project.measures);
            let times = NoteTimes::build(&project.notes, &tempo_map);
            let none = assign_tabs(&mut project.notes, &times, &project.tuning, project.capo, &TabOptions::default());
            self.warn.add_n("Notes without a string/fret were placed automatically", unplaced - none.len());
            self.warn.add_n("Notes outside the playable range of the tuning have no string/fret", none.len());
        }
        project.validate().map_err(|e| ImportError(e.to_string()))?;
        Ok(Import { project, warnings: self.warn.strings() })
    }
}

/// Turns every later occurrence of a bar into a copy of its first one, and marks the sections. False (project untouched) when the
/// result would not hold together.
fn copy_later(p: &mut Project, plan: &[(usize, u8)]) -> bool {
    if plan.iter().all(|x| x.1 == 0) {
        return false;
    }
    let mut q = p.clone();
    let first = |l: usize| plan.iter().position(|x| x.0 == plan[l].0).unwrap_or(l);
    let ids: Vec<u64> = q.measures.iter().map(|m| m.id).collect();
    let mut gone = std::collections::HashSet::new();
    for l in (0..plan.len()).filter(|&l| first(l) != l) {
        q.measures[l].repeat_of = Some(ids[first(l)]);
        gone.extend(q.notes.iter().filter(|n| n.start.measure == ids[l]).map(|n| n.id));
    }
    for (l, m) in q.measures.iter_mut().enumerate() {
        m.repeat_pass = plan[l].1;
    }
    let mut at = 0;
    while at < plan.len() {
        if plan[at].1 == 0 {
            at += 1;
            continue;
        }
        let end = (at..plan.len()).take_while(|&l| plan[l].1 > 0 && (l == at || plan[l].1 >= plan[l - 1].1)).last().unwrap_or(at);
        let plays = plan[at..=end].iter().map(|x| x.1).max().unwrap_or(2);
        let last_real = (at..=end).rfind(|&l| first(l) == l).unwrap_or(end);
        (q.measures[at].repeat_start, q.measures[last_real].repeat_end) = (true, Some(plays));
        at = end + 1;
    }
    q.notes.retain(|n| !gone.contains(&n.id));
    let copy = |id: u64| q.measures.iter().any(|m| m.id == id && m.repeat_of.is_some());
    let clipped: Vec<(usize, bool, bool)> = q.notes.iter().enumerate().map(|(i, n)| (i, n.link_to.is_some_and(|t| gone.contains(&t)), copy(n.end.measure))).collect();
    for (i, unlink, clip) in clipped {
        let n = &mut q.notes[i];
        if unlink {
            n.link_to = None;
        }
        if clip {
            n.end.tick = 0;
        }
        if n.legato.is_some_and(|l| gone.contains(&l.from)) {
            n.legato = None;
        }
    }
    if q.validate().is_err() {
        return false;
    }
    *p = q;
    true
}

fn same_string(a: &Note, b: &Note) -> bool {
    !matches!((a.string_fret, b.string_fret), (Some((x, _)), Some((y, _))) if x != y)
}
