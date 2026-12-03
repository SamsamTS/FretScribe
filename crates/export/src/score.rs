//! The intermediate score both writers read: the staff layout (quantised values, ties, tuplets, rests) joined with
//! each note's string/fret and effects.

use std::collections::{HashMap, HashSet};

use fretscribe_core::{Legato, Note, Project, Technique, TimeSignature};
use fretscribe_notation::staff::{self, Duration, LinkKind, StaffOptions};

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

pub(crate) struct Bar {
    pub time_sig: TimeSignature,
    pub tempo: f64,
    pub let_ring: bool,
    pub events: Vec<Ev>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tup {
    Start,
    Mid,
    Stop,
}

pub(crate) struct Ev {
    pub dur: Duration,
    pub rest: bool,
    pub whole_bar: bool,
    pub tuplet: Option<Tup>,
    pub graces: Vec<Grace>,
    pub notes: Vec<Nt>,
}

pub(crate) struct Grace {
    pub midi: u8,
    pub dead: bool,
    pub slashed: bool,
    pub placement: Option<(u8, u8)>,
}

#[derive(Default)]
pub(crate) struct Fx {
    pub dead: bool,
    pub harmonic: Option<Harmonic>,
    pub palm_mute: bool,
    pub vibrato: bool,
    pub slide_out: bool,
    pub slide_in: bool,
    pub legato_out: Option<Legato>,
    pub legato_in: Option<Legato>,
    /// Pitch offsets in semitones from the note after each step of a bend chain (empty: no bend).
    pub bend: Vec<i32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Harmonic {
    Natural,
    Pinch,
}

pub(crate) struct Nt {
    pub midi: u8,
    /// `(string, fret)`, string 0 = lowest, fret as on the neck.
    pub placement: Option<(u8, u8)>,
    pub tie_prev: bool,
    pub tie_next: bool,
    pub fx: Fx,
}

pub(crate) fn reference_warning(p: &Project) -> Option<String> {
    ((p.reference_hz - 440.0).abs() > f32::EPSILON).then(|| format!("Reference pitch {} Hz can't be stored", p.reference_hz))
}

pub(crate) fn count(out: &mut Vec<String>, n: usize, text: &str) {
    if n > 0 {
        out.push(format!("{text} ({n})"));
    }
}

pub(crate) fn build(p: &Project, o: &ExportOptions) -> Score {
    let opts = StaffOptions { beat_rule: o.strict_beats, guitar_octave: o.guitar_8vb, ..StaffOptions::default() };
    let lay = staff::layout(&p.notes, &p.measures, &opts);
    let by_id: HashMap<u64, &Note> = p.notes.iter().map(|n| (n.id, n)).collect();
    let (mut unplaced, mut loose_bends) = (0, 0);

    // A bend chain is one sounding note: the notes that follow its head become ties of the head's pitch.
    let mut heads: HashMap<u64, Vec<i32>> = HashMap::new();
    let mut fused: HashMap<u64, u64> = HashMap::new();
    let mut tie_on: HashSet<u64> = HashSet::new();
    let mut out_of: HashMap<u64, LinkKind> = HashMap::new();
    let mut into: HashMap<u64, LinkKind> = HashMap::new();
    let mut links: Vec<_> = lay.links.iter().collect();
    links.sort_by_key(|l| lay.note_ref(l.from).map_or(usize::MAX, |r| r.first));
    for l in links {
        let (Some(a), Some(b)) = (lay.note_ref(l.from), lay.note_ref(l.to)) else { continue };
        if l.kind == LinkKind::Bend {
            if b.first == a.last + 1 && !a.grace && !b.grace && !fused.contains_key(&l.to) {
                let head = fused.get(&l.from).copied().unwrap_or(l.from);
                let (Some(h), Some(t)) = (by_id.get(&head), by_id.get(&l.to)) else { continue };
                let offsets = heads.entry(head).or_insert_with(|| vec![0]);
                offsets.push(i32::from(t.midi) - i32::from(h.midi));
                fused.insert(l.to, head);
                tie_on.insert(l.from);
            } else {
                loose_bends += 1;
            }
        } else {
            out_of.insert(l.from, l.kind);
            into.insert(l.to, l.kind);
        }
    }

    let mut tuplet_pos: HashMap<usize, Tup> = HashMap::new();
    for t in &lay.tuplets {
        for (k, &e) in t.events.iter().enumerate() {
            let pos = if k == 0 { Tup::Start } else if k + 1 == t.events.len() { Tup::Stop } else { Tup::Mid };
            tuplet_pos.insert(e, pos);
        }
    }

    let tol = o.tempo_tolerance_pct.max(0.0) / 100.0;
    let mut held = f64::NAN;
    let mut bars: Vec<Bar> = lay
        .measures
        .iter()
        .map(|m| {
            let t = p.measures[m.index].tempo_bpm;
            if held.is_nan() || (t - held).abs() > held * tol {
                held = t;
            }
            Bar { time_sig: m.time_sig, tempo: held, let_ring: m.let_ring, events: Vec::new() }
        })
        .collect();
    let mut carry: HashSet<u64> = HashSet::new();
    for (idx, e) in lay.events.iter().enumerate() {
        let mut next_carry = HashSet::new();
        let notes = e
            .notes
            .iter()
            .filter_map(|sn| {
                let head = fused.get(&sn.id).copied();
                let eff = head.unwrap_or(sn.id);
                let src = by_id.get(&eff)?;
                let r = lay.note_ref(sn.id)?;
                let (first, last) = (r.first == idx, r.last == idx);
                let tie_next = sn.tie_next || (last && tie_on.contains(&sn.id));
                if tie_next {
                    next_carry.insert(eff);
                }
                let mut fx = Fx::default();
                if head.is_none() {
                    if first {
                        fx.dead = sn.technique == Some(Technique::Dead);
                        fx.palm_mute = sn.technique == Some(Technique::PalmMute);
                        fx.harmonic = match sn.technique {
                            Some(Technique::Harmonic) => Some(Harmonic::Natural),
                            Some(Technique::PinchHarmonic) => Some(Harmonic::Pinch),
                            _ => None,
                        };
                        fx.vibrato = sn.vibrato;
                        fx.bend = heads.get(&sn.id).cloned().unwrap_or_default();
                        fx.slide_in = into.get(&sn.id) == Some(&LinkKind::Slide);
                        fx.legato_in = legato(into.get(&sn.id));
                    }
                    if last {
                        fx.slide_out = out_of.get(&sn.id) == Some(&LinkKind::Slide);
                        fx.legato_out = legato(out_of.get(&sn.id));
                    }
                }
                let placement = src.string_fret;
                unplaced += usize::from(placement.is_none() && first && head.is_none());
                Some(Nt { midi: src.midi, placement, tie_prev: carry.contains(&eff), tie_next, fx })
            })
            .collect();
        carry = next_carry;
        let graces = e
            .graces
            .iter()
            .map(|g| Grace {
                midi: g.midi,
                dead: g.dead,
                slashed: g.slashed,
                placement: by_id.get(&g.id).and_then(|n| n.string_fret),
            })
            .collect();
        if let Some(bar) = bars.get_mut(e.measure) {
            bar.events.push(Ev { dur: e.duration, rest: e.rest, whole_bar: e.whole_measure, tuplet: tuplet_pos.get(&idx).copied(), graces, notes });
        }
    }

    let mut warnings = Vec::new();
    warnings.extend(reference_warning(p));
    count(&mut warnings, loose_bends, "Bends not followed directly by their target were exported as plain notes");
    Score { title: o.title.clone(), artist: o.artist.clone(), tuning: p.tuning.open_strings.clone(), capo: p.capo, octave_down: o.guitar_8vb, bars, unplaced, warnings }
}

fn legato(kind: Option<&LinkKind>) -> Option<Legato> {
    match kind? {
        LinkKind::HammerOn => Some(Legato::HammerOn),
        LinkKind::PullOff => Some(Legato::PullOff),
        _ => None,
    }
}
