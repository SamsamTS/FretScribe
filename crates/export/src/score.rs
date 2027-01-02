//! The intermediate score both writers read: the staff layout (quantised values, ties, tuplets, rests) joined with
//! each note's string/fret and effects.

use std::collections::{HashMap, HashSet};

use fretscribe_core::{GraceKind, Legato, Note, Project, Technique, TimeSignature};
use fretscribe_notation::staff::{self, Base, Duration, LinkKind, StaffOptions};

use crate::compact::compact;
use crate::ExportOptions;

pub(crate) struct Score {
    pub title: String,
    pub artist: String,
    /// Open strings, lowest first.
    pub tuning: Vec<u8>,
    pub capo: u8,
    pub octave_down: bool,
    pub bars: Vec<Bar>,
    /// Notes with no string/fret.
    pub unplaced: usize,
    pub warnings: Vec<String>,
}

#[derive(PartialEq)]
pub(crate) struct Bar {
    pub time_sig: TimeSignature,
    pub tempo: f64,
    pub let_ring: bool,
    pub events: Vec<Ev>,
    pub repeat_open: bool,
    /// Plays of the repeat closed after this bar, 0 when none.
    pub repeat_close: u8,
    /// Passes this bar plays on (bit 0 = the first), 0 = all.
    pub ending: u8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tup {
    Start,
    Mid,
    Stop,
}

#[derive(PartialEq)]
pub(crate) struct Ev {
    pub dur: Duration,
    pub rest: bool,
    pub whole_bar: bool,
    pub tuplet: Option<Tup>,
    pub graces: Vec<Grace>,
    pub notes: Vec<Nt>,
    /// A brush stroke over the chord, on its first piece when a tie splits it.
    pub arp: Option<Arp>,
    /// A chord name shown over the event.
    pub chord: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Arp {
    pub up: bool,
    /// Time between two neighbouring notes, in beats.
    pub step: f64,
    pub before_beat: bool,
}

impl Arp {
    /// The speed as a note value (4 = quarter ... 128): the one nearest the step, on a log scale.
    pub(crate) fn value(self) -> u16 {
        [4_u16, 8, 16, 32, 64, 128].into_iter().min_by(|&x, &y| (self.step * f64::from(x) / 4.0).ln().abs().total_cmp(&(self.step * f64::from(y) / 4.0).ln().abs())).unwrap_or(16)
    }
}

#[derive(PartialEq)]
pub(crate) struct Grace {
    pub midi: u8,
    pub dead: bool,
    pub ghost: bool,
    pub slashed: bool,
    pub placement: Option<(u8, u8)>,
    /// How the grace note goes on to its main note.
    pub link: Option<LinkKind>,
    /// The length it has in the editor.
    pub dur: Duration,
}

#[derive(Clone, Default, PartialEq)]
pub(crate) struct Fx {
    pub dead: bool,
    pub ghost: bool,
    /// `Tap`, `Slap` or `Pop` (a beat effect in Guitar Pro).
    pub slap: Option<Technique>,
    pub harmonic: Option<Harmonic>,
    pub palm_mute: bool,
    pub vibrato: bool,
    pub slide_out: Option<Slide>,
    pub slide_in: Option<Slide>,
    pub legato_out: Option<Legato>,
    pub legato_in: Option<Legato>,
    /// Pitch offsets in semitones from the written note after each step of a bend chain (empty: no bend).
    pub bend: Vec<i32>,
    /// The bend graph of this beat as `(position in 0..=12, quarter tones)`: Guitar Pro 7 reads each tied beat's own graph.
    pub graph: Vec<(i64, i32)>,
    /// Guitar Pro 7: where the graph's move ends, as a percentage of the beat (a bend of its own ends before the beat does).
    pub pct: Option<f64>,
    /// The chain starts with a downward step: the note starts bent (`bend[0]` above the written pitch).
    pub pre_bend: bool,
}

/// A slide between two notes, or a mark where a slide starts or ends (the dead note that carried it is not written).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Slide {
    Legato,
    Shift,
    FromBelow,
    FromAbove,
    OutDown,
    OutUp,
}

impl Slide {
    pub fn of(kind: LinkKind) -> Option<Self> {
        match kind {
            LinkKind::Slide => Some(Self::Legato),
            LinkKind::ShiftSlide => Some(Self::Shift),
            _ => None,
        }
    }

    /// The GPIF `Slide` flag bit.
    pub fn flag(self) -> u8 {
        match self {
            Self::Shift => 1,
            Self::Legato => 2,
            Self::OutDown => 4,
            Self::OutUp => 8,
            Self::FromBelow => 16,
            Self::FromAbove => 32,
        }
    }

    pub fn is_mark(self) -> bool {
        !matches!(self, Self::Legato | Self::Shift)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Harmonic {
    Natural,
    Pinch,
}

#[derive(Clone, PartialEq)]
pub(crate) struct Nt {
    pub midi: u8,
    /// `(string, fret)`, string 0 = lowest, fret as on the neck.
    pub placement: Option<(u8, u8)>,
    pub tie_prev: bool,
    pub tie_next: bool,
    pub fx: Fx,
}

impl Score {
    /// Ghost grace notes, and with `all` the ghost notes too.
    pub fn ghosts(&self, all: bool) -> usize {
        let events = self.bars.iter().flat_map(|b| &b.events);
        events.map(|e| e.graces.iter().filter(|g| g.ghost).count() + if all { e.notes.iter().filter(|n| n.fx.ghost).count() } else { 0 }).sum()
    }
}

pub(crate) fn reference_warning(p: &Project) -> Option<String> {
    ((p.reference_hz - 440.0).abs() > f32::EPSILON).then(|| format!("Reference pitch {} Hz can't be stored", p.reference_hz))
}

pub(crate) fn count(out: &mut Vec<String>, n: usize, text: &str) {
    if n > 0 {
        out.push(format!("{text} ({n})"));
    }
}

/// `merge_bends` (Guitar Pro 7): a bend and its landing note are one beat, the bend's end set by their lengths.
/// `keep_graces`: several grace notes of one note stay graces (Guitar Pro 5 has one: they become regular notes).
pub(crate) fn build(source: &Project, o: &ExportOptions, keep_graces: bool, merge_bends: bool) -> Score {
    // The copies hold no notes: the layout reads the project with them written out.
    let copies = source.measures.iter().filter(|m| m.repeat_of.is_some()).count();
    let expanded = (copies > 0).then(|| fretscribe_core::repeat::expand(source).project);
    let p = expanded.as_ref().unwrap_or(source);
    let opts = StaffOptions { beat_rule: o.strict_beats, guitar_octave: o.guitar_8vb, merge_bends, ..StaffOptions::default() };
    // A tie between a bend's destination and the next bend is a step of the chain, not a tied note of its own.
    // A dead note joined by a slide only marks where the slide starts or ends: the real note carries it.
    let marked = staff::mark_slides(&p.notes);
    let slide = |m: staff::SlideMark| match m {
        staff::SlideMark::FromBelow => Slide::FromBelow,
        staff::SlideMark::FromAbove => Slide::FromAbove,
        staff::SlideMark::OutDown => Slide::OutDown,
        staff::SlideMark::OutUp => Slide::OutUp,
    };
    let mark_in: HashMap<u64, Slide> = marked.into.iter().map(|(&id, m)| (id, slide(m.0))).collect();
    let mark_out: HashMap<u64, Slide> = marked.out.iter().map(|(&id, m)| (id, slide(m.0))).collect();
    let notes = marked.notes.into_owned();
    let lay = staff::layout(&notes, &p.measures, &opts);
    let arps = arpeggios(p);
    let by_id: HashMap<u64, &Note> = notes.iter().map(|n| (n.id, n)).collect();
    let (mut unplaced, mut loose_bends) = (0, 0);

    // A bend chain is one sounding note: the notes that follow its head become ties of the head's pitch.
    let mut heads: HashMap<u64, Vec<i32>> = HashMap::new();
    let mut fused: HashMap<u64, u64> = HashMap::new();
    let mut chain: HashMap<u64, Vec<u64>> = HashMap::new();
    let mut tie_on: HashSet<u64> = HashSet::new();
    let mut out_of: HashMap<u64, LinkKind> = HashMap::new();
    let mut into: HashMap<u64, LinkKind> = HashMap::new();
    let mut links: Vec<_> = lay.links.iter().collect();
    links.sort_by_key(|l| lay.note_ref(l.from).map_or(usize::MAX, |r| r.first));
    // The last note of each bend chain, by id.
    let mut tails: HashMap<u64, u64> = HashMap::new();
    let pre: HashSet<u64> = notes.iter().filter_map(|g| g.grace_of.filter(|g| g.kind == GraceKind::PreBend).map(|g| g.main)).collect();
    for l in links {
        let (Some(a), Some(b)) = (lay.note_ref(l.from), lay.note_ref(l.to)) else { continue };
        let head = fused.get(&l.from).copied().unwrap_or(l.from);
        let (Some(h), Some(f), Some(t)) = (by_id.get(&head), by_id.get(&l.from), by_id.get(&l.to)) else { continue };
        let next = b.first == a.last + 1 && !a.grace && !b.grace && !fused.contains_key(&l.to);
        // A tie goes on with the same sounding note when a bend is in the chain: one that starts at the tie, goes through it, or the pre-bend before it.
        let bendy = fused.contains_key(&l.from) || f.midi != t.midi || pre.contains(&head) || [l.from, l.to].iter().any(|id| lay.bends.contains_key(id));
        if !matches!(l.kind, LinkKind::Bend | LinkKind::Tied) {
            out_of.insert(l.from, l.kind);
            into.insert(l.to, l.kind);
        } else if next && (l.kind == LinkKind::Bend || bendy) {
            heads.entry(head).or_insert_with(|| vec![0]).push(i32::from(t.midi) - i32::from(h.midi));
            fused.insert(l.to, head);
            chain.entry(head).or_default().push(l.to);
            tie_on.insert(l.from);
            tails.remove(&l.from);
            tails.insert(l.to, head);
        } else if l.kind == LinkKind::Bend {
            loose_bends += 1;
        }
    }
    for &id in lay.bends.keys().filter(|id| !fused.contains_key(id)) {
        heads.entry(id).or_insert_with(|| vec![0]);
    }

    // A pre-bend note (the fretted pitch below its main note) is written as the chain's pitch, the main note's level above it.
    let mut base_of: HashMap<u64, u64> = HashMap::new();
    for g in notes.iter().filter(|n| n.grace_of.is_some_and(|g| g.kind == GraceKind::PreBend)) {
        let main = g.grace_of.map_or(0, |g| g.main);
        let d = by_id.get(&main).map_or(0, |m| i32::from(m.midi) - i32::from(g.midi));
        if d > 0 {
            heads.entry(main).or_insert_with(|| vec![0]).iter_mut().for_each(|o| *o += d);
            base_of.insert(main, g.id);
        }
    }
    // A chain that first goes down is a pre-bend: the note written is the one it releases to.
    for (head, offsets) in &mut heads {
        if base_of.contains_key(head) {
            continue;
        }
        if offsets.get(1).is_some_and(|&d| d < 0) {
            if let Some((&first, _)) = fused.iter().filter(|(_, h)| *h == head).min_by_key(|(id, _)| lay.note_ref(**id).map_or(usize::MAX, |r| r.first)) {
                let base = offsets[1];
                offsets.iter_mut().for_each(|o| *o -= base);
                base_of.insert(*head, first);
            }
        }
    }
    // A pre-bend that bends on and ends on a bent note, with nothing after it, is a single bending note: the note it lands on is not written.
    let mut dropped: HashSet<u64> = HashSet::new();
    for (&tail, head) in &tails {
        let notes = chain.get(head).map(Vec::as_slice).unwrap_or_default();
        if base_of.contains_key(head) && heads.get(head).and_then(|o| o.last()).is_some_and(|&level| level != 0) && notes.last() == Some(&tail) {
            let before = notes.len().checked_sub(2).map_or(*head, |k| notes[k]);
            dropped.insert(tail);
            tie_on.remove(&before);
        }
    }
    let mut tuplet_pos: HashMap<usize, Tup> = HashMap::new();
    let mut group_of: HashMap<usize, usize> = HashMap::new();
    for (g, t) in lay.tuplets.iter().enumerate() {
        for (k, &e) in t.events.iter().enumerate() {
            group_of.insert(e, g);
            let pos = if k == 0 {
                Tup::Start
            } else if k + 1 == t.events.len() {
                Tup::Stop
            } else {
                Tup::Mid
            };
            tuplet_pos.insert(e, pos);
        }
    }

    let tol = o.tempo_tolerance_pct.max(0.0) / 100.0;
    let tempos: Vec<f64> = lay.measures.iter().map(|m| p.measures[m.index].tempo_bpm).collect();
    let mut avg = Vec::with_capacity(tempos.len());
    let mut i = 0;
    while i < tempos.len() {
        let j = tempos[i..].iter().position(|t| (t - tempos[i]).abs() > tempos[i] * tol).map_or(tempos.len(), |k| i + k);
        let mean = (tempos[i..j].iter().sum::<f64>() / (j - i) as f64).round();
        avg.extend(std::iter::repeat_n(mean, j - i));
        i = j;
    }
    let mut bars: Vec<Bar> =
        lay.measures.iter().zip(avg).map(|(m, tempo)| Bar { time_sig: m.time_sig, tempo, let_ring: m.let_ring, events: Vec::new(), repeat_open: false, repeat_close: 0, ending: 0 }).collect();
    let mut carry: HashSet<u64> = HashSet::new();
    // Tuplet brackets are dropped where a grace conversion rewrote some of their events.
    let (mut marked, mut broken): (Vec<(usize, usize, usize)>, HashSet<usize>) = (Vec::new(), HashSet::new());
    let mut defer: Option<(usize, usize, Vec<Nt>, i64)> = None;
    for (idx, e) in lay.events.iter().enumerate() {
        let mut next_carry = HashSet::new();
        let notes: Vec<Nt> = e
            .notes
            .iter()
            .filter_map(|sn| {
                if dropped.contains(&sn.id) {
                    return None;
                }
                let head = fused.get(&sn.id).copied();
                let eff = head.unwrap_or(sn.id);
                let src = by_id.get(base_of.get(&eff).unwrap_or(&eff))?;
                let r = lay.note_ref(sn.id)?;
                let (first, last) = (r.first == idx, r.last == idx);
                let tie_next = sn.tie_next || (last && tie_on.contains(&sn.id));
                if tie_next {
                    next_carry.insert(eff);
                }
                let mut fx = Fx::default();
                if head.is_none() && first {
                    fx.dead = sn.technique == Some(Technique::Dead);
                    fx.palm_mute = sn.technique == Some(Technique::PalmMute);
                    fx.harmonic = match sn.technique {
                        Some(Technique::Harmonic) => Some(Harmonic::Natural),
                        Some(Technique::PinchHarmonic) => Some(Harmonic::Pinch),
                        _ => None,
                    };
                    fx.vibrato = sn.vibrato;
                    fx.ghost = sn.ghost;
                    fx.slap = sn.technique.filter(|t| t.is_slap());
                    fx.bend = heads.get(&sn.id).cloned().unwrap_or_default();
                    fx.pre_bend = base_of.contains_key(&sn.id);
                    fx.slide_in = into.get(&sn.id).copied().and_then(Slide::of).or(mark_in.get(&sn.id).copied());
                    fx.legato_in = legato(into.get(&sn.id));
                }
                // The notes a bend chain goes on with are the head's, tied.
                if head.is_some() {
                    fx.ghost = by_id.get(&eff).is_some_and(|h| h.ghost);
                }
                // Each beat of a bend chain carries its own graph: a note with a bend link bends over its whole length into the
                // next note's level, which then holds.
                if let Some(offsets) = heads.get(&eff) {
                    if let Some(j) = std::iter::once(&eff).chain(chain.get(&eff).into_iter().flatten()).position(|id| *id == sn.id) {
                        let span = lay.bends.get(&sn.id);
                        let ticks = |from: usize, to: usize| lay.events[from..to].iter().map(|v| v.duration.ticks()).sum::<i64>();
                        let a = offsets[j];
                        let c = span.map_or_else(|| offsets.get(j + 1).copied().unwrap_or(a), |s| a + s.semis);
                        let own = ticks(idx, idx + 1);
                        let (total, before) = (ticks(r.first, r.last + 1), ticks(r.first, idx));
                        // The move ends `reach` ticks into the note; the levels between the beats of a long bend are never whole semitones:
                        // the import tells them from a new note's.
                        let reach = span.map_or(total, |s| (total as f64 * s.pct / 100.0).round() as i64).max(1);
                        let at = |t: i64| {
                            let q = ((2 * (i64::from(a) * reach + i64::from(c - a) * t.min(reach)) + reach / 2).div_euclid(reach)) as i32;
                            if t < reach && q % 2 == 0 && t > 0 {
                                q + (c - a).signum()
                            } else {
                                q
                            }
                        };
                        let bends = offsets.iter().any(|&o| o != 0) || std::iter::once(&eff).chain(chain.get(&eff).into_iter().flatten()).any(|id| lay.bends.contains_key(id));
                        fx.graph = if bends { vec![(0, at(before)), (12, at(before + own))] } else { Vec::new() };
                        let inside = span.is_some() && (before + 1..before + own).contains(&reach);
                        fx.pct = if inside {
                            Some(((reach - before) as f64 / own as f64 * 1e8).round() / 1e6)
                        } else if span.is_none() && a != c && total == own {
                            Some(50.0)
                        } else {
                            None
                        };
                    }
                }
                // The end of a chain links on like any note.
                if last {
                    fx.slide_out = out_of.get(&sn.id).copied().and_then(Slide::of).or(mark_out.get(&sn.id).copied());
                    fx.legato_out = legato(out_of.get(&sn.id));
                }
                let placement = src.string_fret;
                unplaced += usize::from(placement.is_none() && first && head.is_none());
                Some(Nt { midi: src.midi, placement, tie_prev: carry.contains(&eff), tie_next, fx })
            })
            .collect();
        carry = next_carry;
        let graces: Vec<Grace> = e
            .graces
            .iter()
            .map(|g| Grace {
                midi: g.midi,
                dead: g.dead,
                ghost: g.ghost,
                slashed: g.slashed,
                placement: by_id.get(&g.id).and_then(|n| n.string_fret),
                link: out_of.get(&g.id).copied(),
                dur: Duration { base: Base::ThirtySecond, dots: 0, triplet: false },
            })
            .collect();
        if let Some((end, ..)) = &defer {
            if idx == *end {
                let (_, b, mut first, ticks) = defer.take().unwrap();
                for (f, l) in first.iter_mut().zip(&notes) {
                    (f.tie_next, f.fx.legato_out, f.fx.slide_out) = (l.tie_next, l.fx.legato_out, l.fx.slide_out);
                }
                bars[b].events.extend(split(Ev { dur: Duration::WHOLE, rest: false, whole_bar: false, tuplet: None, arp: None, chord: None, graces: Vec::new(), notes: first }, pieces(ticks, 2)));
            }
            continue;
        }
        let tuplet = tuplet_pos.get(&idx).copied();
        let main = e.graces.first().and_then(|g| by_id.get(&g.id)).and_then(|g| g.grace_of).and_then(|gn| by_id.get(&gn.main));
        // The main note may go on over several events: they are rewritten together.
        let run_end = main.and_then(|m| lay.note_ref(m.id)).filter(|r| r.first == idx).map_or(idx, |r| r.last);
        let ids = |k: usize| lay.events[k].notes.iter().map(|n| n.id);
        let run = (idx..=run_end).all(|k| lay.events[k].measure == e.measure && ids(k).eq(ids(idx)));
        let run_end = if run { run_end } else { idx };
        let total: i64 = lay.events[idx..=run_end].iter().map(|v| v.duration.ticks()).sum();
        let conv = main.filter(|_| e.graces.len() > 1 && !keep_graces && !e.rest).and_then(|main| convert(e, main, total, &by_id, bars_prev(&bars, e.measure)));
        let Some(bar) = bars.get_mut(e.measure) else { continue };
        let Some(c) = conv else {
            marked.extend(group_of.get(&idx).map(|&g| (e.measure, bar.events.len(), g)));
            let mut graces = graces;
            for (k, _, d) in main.and_then(|m| grace_durs(e, m, &by_id)).unwrap_or_default() {
                graces[k].dur = d;
            }
            bar.events.push(Ev {
                dur: e.duration,
                rest: e.rest || notes.is_empty(),
                whole_bar: e.whole_measure,
                tuplet,
                graces,
                notes,
                arp: arps.get(&e.notes.first().map_or(0, |n| n.id)).copied(),
                chord: None,
            });
            continue;
        };
        let mut graces = graces.into_iter().map(Some).collect::<Vec<_>>();
        let mut gev = |k: usize, dur: Duration| {
            let (mark, gr) = (&e.graces[k], graces[k].take().unwrap());
            let fx = Fx {
                dead: gr.dead,
                ghost: gr.ghost,
                slide_out: out_of.get(&mark.id).copied().and_then(Slide::of),
                legato_out: legato(out_of.get(&mark.id)),
                legato_in: legato(into.get(&mark.id)),
                ..Fx::default()
            };
            let nt = Nt { midi: gr.midi, placement: gr.placement, tie_prev: false, tie_next: false, fx };
            Ev { dur, rest: false, whole_bar: false, tuplet: None, arp: None, chord: None, graces: Vec::new(), notes: vec![nt] }
        };
        let before: Vec<Ev> = c.before.into_iter().map(|(k, d)| gev(k, d)).collect();
        let on: Vec<Ev> = c.on.into_iter().map(|(k, d)| gev(k, d)).collect();
        if let Some((tb, keep)) = c.shrink {
            let prev = bars[tb].events.pop().unwrap();
            bars[tb].events.extend(split(prev, pieces(keep, 2)));
            bars[tb].events.extend(before);
        } else {
            bars[e.measure].events.extend(before);
        }
        let bar = &mut bars[e.measure];
        bar.events.extend(on);
        broken.extend((idx..=run_end).filter_map(|k| group_of.get(&k).copied()));
        if run_end > idx {
            defer = Some((run_end, e.measure, notes, c.main));
        } else {
            bar.events.extend(split(Ev { dur: e.duration, rest: false, whole_bar: false, tuplet: None, arp: None, chord: None, graces: Vec::new(), notes }, pieces(c.main, 2)));
        }
    }

    for (b, pos, _) in marked.into_iter().filter(|m| broken.contains(&m.2)) {
        bars[b].events[pos].tuplet = None;
    }
    let mut early = 0;
    if o.chords {
        let measures: Vec<usize> = lay.measures.iter().map(|m| m.index).collect();
        early = name_chords(&mut bars, &measures, p, &o.chord_names);
    }
    if o.trim_trailing {
        bars.truncate(lay.measures.iter().rposition(|m| m.has_content).map_or(0, |i| i + 1));
    }
    // The padding before the first measure is not a bar of the score.
    let skip = lay.measures.iter().take_while(|m| m.index < p.ignored_head()).count().min(bars.len());
    bars.drain(..skip);
    if copies > 0 && !o.expand_repeats {
        write_repeats(&mut bars, &lay.measures[skip..], &source.measures, o);
    }
    let mut warnings = Vec::new();
    warnings.extend(reference_warning(p));
    count(&mut warnings, loose_bends, "Bends not followed directly by their target were exported as plain notes");
    count(&mut warnings, early, "Chord names inside a longer note or rest were moved to its start");
    Score { title: o.title.clone(), artist: o.artist.clone(), tuning: p.tuning.open_strings.clone(), capo: p.capo, octave_down: o.guitar_8vb, bars, unplaced, warnings }
}

/// Folds the bars that are copies into repeat bars and endings, in written order.
fn write_repeats(bars: &mut Vec<Bar>, laid: &[staff::MeasureLayout], measures: &[fretscribe_core::Measure], o: &ExportOptions) {
    let source: Vec<usize> = laid.iter().take(bars.len()).map(|m| fretscribe_core::repeat::source(measures, m.index)).collect();
    // Copies of one measure that also come out the same: a tie into one and not another tells them apart.
    let mut keys: Vec<usize> = Vec::with_capacity(source.len());
    for b in 0..source.len() {
        let key = (0..b).find(|&a| keys[a] == a && source[a] == source[b] && share(bars, &keys, a, b));
        keys.push(key.unwrap_or(b));
    }
    let mut old: Vec<Option<Bar>> = bars.drain(..).map(Some).collect();
    bars.extend(compact(&keys, o.min_repeat_bars, o.max_endings).into_iter().filter_map(|w| {
        let mut bar = old[w.bar].take()?;
        (bar.repeat_open, bar.repeat_close, bar.ending) = (w.open, w.close, w.ending);
        Some(bar)
    }));
}

type Marks = Vec<(Option<Legato>, Option<Legato>)>;

/// Takes the legato marks (in, out) of every note off a bar.
fn take_marks(bar: &mut Bar) -> Marks {
    bar.events.iter_mut().flat_map(|e| &mut e.notes).map(|n| (n.fx.legato_in.take(), n.fx.legato_out.take())).collect()
}

fn put_marks(bar: &mut Bar, marks: &Marks) {
    for (n, &(i, o)) in bar.events.iter_mut().flat_map(|e| &mut e.notes).zip(marks) {
        (n.fx.legato_in, n.fx.legato_out) = (i, o);
    }
}

/// Whether bar `b` can be written as bar `a`. They may differ by legato marks between two notes of one
/// pitch, which Guitar Pro files carry where a repeat wraps round: every bar then gets all of them.
fn share(bars: &mut [Bar], keys: &[usize], a: usize, b: usize) -> bool {
    let (x, y) = (take_marks(&mut bars[a]), take_marks(&mut bars[b]));
    let same = bars[a] == bars[b];
    let all: Marks = x.iter().zip(&y).map(|(x, y)| (x.0.or(y.0), x.1.or(y.1))).collect();
    put_marks(&mut bars[a], &x);
    put_marks(&mut bars[b], &y);
    let members: Vec<usize> = (0..b).filter(|&m| keys[m] == a).chain([b]).collect();
    let harmless = |m: usize| {
        let has = bars[m].events.iter().flat_map(|e| &e.notes);
        has.zip(&all).all(|(n, &(i, o))| {
            let Some((string, fret)) = n.placement else { return (i.is_some(), o.is_some()) == (n.fx.legato_in.is_some(), n.fx.legato_out.is_some()) };
            let there = |nt: &Nt| nt.placement.filter(|p| p.0 == string).map(|p| p.1 == fret);
            let before = || m.checked_sub(1).and_then(|k| bars[k].events.iter().rev().find_map(|e| e.notes.iter().find_map(there)));
            let after = || bars.get(m + 1).and_then(|bar| bar.events.iter().find_map(|e| e.notes.iter().find_map(there)));
            (i.is_none() || n.fx.legato_in.is_some() || before() == Some(true)) && (o.is_none() || n.fx.legato_out.is_some() || after() == Some(true))
        })
    };
    let shared = same && members.iter().all(|&m| harmless(m));
    if shared {
        members.into_iter().chain([a]).for_each(|m| put_marks(&mut bars[m], &all));
    }
    shared
}

/// Puts each name on the event sounding at its time; the count is of those that are not at the start of one.
fn name_chords(bars: &mut [Bar], measures: &[usize], p: &Project, names: &[(f64, String)]) -> usize {
    let mut early = 0;
    for (sec, name) in names {
        let Some(m) = p.measures.iter().rposition(|m| m.start_sec <= sec + 1e-3) else { continue };
        let tick = ((sec - p.measures[m].start_sec) * p.measures[m].tempo_bpm / 60.0 * fretscribe_core::TICKS_PER_BEAT as f64).round() as i64;
        let Some(bar) = measures.iter().position(|&i| i == m).and_then(|b| bars.get_mut(b)) else { continue };
        let mut at = 0;
        for e in &mut bar.events {
            let end = at + e.dur.ticks();
            if tick < end - 1 {
                early += usize::from(tick > at + 1);
                e.chord = Some(name.clone());
                break;
            }
            at = end;
        }
    }
    early
}

/// The brush strokes by the id of each note of the chord.
fn arpeggios(p: &Project) -> HashMap<u64, Arp> {
    let map = fretscribe_core::TempoMap::new(&p.measures);
    let mut out = HashMap::new();
    for (&id, &(_, g)) in &fretscribe_core::stroke_info(&p.notes, &p.measures) {
        let Some(group) = p.stroke_group(id).filter(|g| g.len() > 1) else { continue };
        let t = |i: u64| p.note(i).and_then(|n| map.pos_to_ticks(n.start)).unwrap_or(0);
        let step = (t(g.main) - t(group[0])) as f64 / (group.len() - 1) as f64 / fretscribe_core::TICKS_PER_BEAT as f64;
        out.insert(id, Arp { up: g.kind == GraceKind::StrokeUp, step, before_beat: !g.on_beat });
    }
    out
}

fn legato(kind: Option<&LinkKind>) -> Option<Legato> {
    match kind? {
        LinkKind::HammerOn => Some(Legato::HammerOn),
        LinkKind::PullOff => Some(Legato::PullOff),
        _ => None,
    }
}

/// How an event with several graces is rewritten: `before` and `on` are (grace index, duration), `shrink`
/// the (bar, ticks kept) of the earlier event that gives up the time of the graces before the beat,
/// `main` the ticks left to the main note.
struct Conv {
    before: Vec<(usize, Duration)>,
    on: Vec<(usize, Duration)>,
    shrink: Option<(usize, i64)>,
    main: i64,
}

/// The bar index and event duration of the event just before the one being built, if it is directly adjacent.
fn bars_prev(bars: &[Bar], measure: usize) -> Option<(usize, Duration, bool)> {
    let tb = if bars.get(measure)?.events.is_empty() { measure.checked_sub(1)? } else { measure };
    bars.get(tb)?.events.last().map(|v| (tb, v.dur, v.tuplet.is_none() && !v.dur.triplet))
}

/// The length of each grace note, from its extent in the editor: `(index, before the beat, duration)`, those before the beat first.
/// On the beat, each lasts until the next one ends; before the beat, each lasts its own length.
fn grace_durs(e: &staff::StaffEvent, main: &Note, by_id: &HashMap<u64, &Note>) -> Option<Vec<(usize, bool, Duration)>> {
    let spans: Vec<(usize, bool, i64)> = e
        .graces
        .iter()
        .enumerate()
        .map(|(k, g)| {
            let n = by_id.get(&g.id)?;
            let early = n.grace().is_some_and(|gn| gn.kind == GraceKind::Acciaccatura);
            let same = |t: fretscribe_core::TimePos, from: fretscribe_core::TimePos| (t.measure == from.measure).then_some(t.tick - from.tick);
            let len = if early { same(n.end, n.start) } else { same(n.end, main.start) };
            Some((k, early, len.unwrap_or(6)))
        })
        .collect::<Option<_>>()?;
    let first = |t: i64| pieces(t, 2).first().copied().or_else(|| pieces(6, 2).first().copied()).unwrap();
    let mut out: Vec<_> = spans.iter().filter(|s| s.1).map(|&(k, _, l)| (k, true, first(l))).collect();
    let mut on_spans: Vec<_> = spans.iter().filter(|s| !s.1).collect();
    on_spans.sort_by_key(|s| s.2);
    let mut at = 0;
    for &&(k, _, end) in &on_spans {
        out.push((k, false, first(end - at)));
        at = end;
    }
    Some(out)
}

/// Durations come from the notes' own extents in the editor: on the beat, each grace lasts until the next
/// one ends and the main note keeps the rest; before the beat, each lasts its length and the previous
/// event gives the time up (the main note does when it cannot).
fn convert(e: &staff::StaffEvent, main: &Note, main_total: i64, by_id: &HashMap<u64, &Note>, prev: Option<(usize, Duration, bool)>) -> Option<Conv> {
    let durs = grace_durs(e, main, by_id)?;
    let mut before: Vec<(usize, Duration)> = durs.iter().filter(|d| d.1).map(|&(k, _, d)| (k, d)).collect();
    let mut on: Vec<(usize, Duration)> = durs.iter().filter(|d| !d.1).map(|&(k, _, d)| (k, d)).collect();
    let used = |v: &[(usize, Duration)]| v.iter().map(|x| x.1.ticks()).sum::<i64>();
    let shrink = prev.filter(|&(_, d, ok)| ok && !before.is_empty() && d.ticks() > used(&before)).map(|(tb, d, _)| (tb, d.ticks() - used(&before)));
    if shrink.is_none() {
        before.append(&mut on);
        on = std::mem::take(&mut before);
    }
    let main_ticks = main_total - used(&on);
    (main_ticks > 0).then_some(Conv { before, on, shrink, main: main_ticks })
}

/// Cuts an event into tied pieces of the given durations; what leaves the note (link, slide) moves to the last piece.
fn split(mut ev: Ev, ps: Vec<Duration>) -> Vec<Ev> {
    let last = ps.len() - 1;
    let tails: Vec<_> = ev.notes.iter().map(|nt| (nt.fx.legato_out, nt.fx.slide_out, nt.tie_next)).collect();
    let mut graces = Some(std::mem::take(&mut ev.graces));
    ps.into_iter()
        .enumerate()
        .map(|(k, dur)| {
            let notes = ev
                .notes
                .iter()
                .zip(&tails)
                .map(|(nt, &(lo, so, tn))| {
                    let fx = if k == 0 {
                        Fx { legato_out: lo.filter(|_| last == 0), slide_out: so.filter(|_| last == 0), ..nt.fx.clone() }
                    } else {
                        Fx { legato_out: lo.filter(|_| k == last), slide_out: so.filter(|_| k == last), ..Fx::default() }
                    };
                    Nt { midi: nt.midi, placement: nt.placement, tie_prev: k > 0 || nt.tie_prev, tie_next: k < last || tn, fx }
                })
                .collect();
            Ev {
                dur,
                rest: ev.rest,
                whole_bar: false,
                tuplet: None,
                graces: if k == 0 { graces.take().unwrap_or_default() } else { Vec::new() },
                notes,
                arp: ev.arp.filter(|_| k == 0),
                chord: ev.chord.take(),
            }
        })
        .collect()
}

/// Values (dotted up to twice, or triplet) adding up to `ticks`, longest first.
pub(crate) fn pieces(mut ticks: i64, max_dots: u8) -> Vec<Duration> {
    let mut out = Vec::new();
    while ticks > 0 {
        let best = [Base::Whole, Base::Half, Base::Quarter, Base::Eighth, Base::Sixteenth, Base::ThirtySecond, Base::SixtyFourth]
            .into_iter()
            .flat_map(|base| [Duration { base, dots: 0, triplet: true }].into_iter().chain((0..=max_dots).map(move |dots| Duration { base, dots, triplet: false })))
            .filter(|d| d.ticks() <= ticks)
            .max_by_key(|d| d.ticks());
        let Some(d) = best else { break };
        ticks -= d.ticks();
        out.push(d);
    }
    out
}

impl Score {
    /// Guitar Pro 5 has no double dots: such events become tied pieces.
    pub(crate) fn single_dots(&mut self) {
        for bar in &mut self.bars {
            bar.events = std::mem::take(&mut bar.events)
                .into_iter()
                .flat_map(|e| {
                    if e.dur.dots > 1 && !e.whole_bar {
                        let ps = pieces(e.dur.ticks(), 1);
                        split(e, ps)
                    } else {
                        vec![e]
                    }
                })
                .collect();
        }
    }
}
