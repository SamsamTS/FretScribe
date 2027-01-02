//! Copied measures on the linear grid.
//!
//! A copy (`repeat_of`) holds no notes: it plays those of an earlier real measure, its source, so the
//! source is always the leftmost occurrence and there are no chains. Start time, tempo and signature
//! belong to the slot. Repeat bars and endings only exist in exported files.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use crate::error::EditError;
use crate::measures::{check_index, check_unlocked};
use crate::model::{Measure, Note, Project, Technique, TimePos, MAX_BPM, MIN_BPM};
use crate::tempo::TempoMap;
use crate::ProjectEdit;

const LABEL: &str = "Copy measures";

/// What to do with what is in the way of new copies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepeatOverlap {
    /// Shift it, and what follows, into the next empty measures.
    Move,
    Overwrite,
}

/// How measures of another time signature take the signature of what is copied onto them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SigFix {
    /// The tempo changes; nothing moves in the audio.
    KeepBarlines,
    /// The barlines move, and all that follows.
    KeepTempo,
}

/// What becomes of the copies of a measure that is deleted or cleared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceCopies {
    /// They keep its notes, as their own.
    Expand,
    /// They are emptied too.
    Clear,
}

/// Index of the real measure that measure `index` shows (itself unless it is a copy).
pub fn source(measures: &[Measure], index: usize) -> usize {
    measures[index].repeat_of.and_then(|id| measures[..index].iter().rposition(|m| m.id == id)).unwrap_or(index)
}

pub(crate) fn sources(measures: &[Measure]) -> Vec<usize> {
    let mut at = HashMap::new();
    measures
        .iter()
        .enumerate()
        .map(|(i, m)| {
            at.insert(m.id, i);
            m.repeat_of.and_then(|id| at.get(&id).copied()).unwrap_or(i)
        })
        .collect()
}

/// Whether the barline before measure `i` breaks the source content (it touches a copy): only ties cross it.
pub(crate) fn is_boundary(src: &[usize], i: usize) -> bool {
    i > 0 && i < src.len() && i - src[i] != i - 1 - src[i - 1]
}

pub fn copy_count(measures: &[Measure], index: usize) -> usize {
    measures.iter().filter(|m| m.repeat_of == Some(measures[index].id)).count()
}

/// Every measure's number: the real ones count along the grid, copies show their source's; the
/// `ignored` leading measures are not numbered.
pub fn display_numbers(measures: &[Measure], ignored: usize) -> Vec<usize> {
    let mut n = 0;
    let mut out: Vec<usize> = Vec::with_capacity(measures.len());
    for (i, src) in sources(measures).into_iter().enumerate() {
        n += usize::from(i >= ignored && src == i);
        out.push(if src == i { n.max(1) } else { out[src] });
    }
    out
}

/// The real measures that `text` names by number, as `1-2, 4`.
pub fn parse_measures(measures: &[Measure], ignored: usize, text: &str) -> Option<Vec<usize>> {
    let numbers = display_numbers(measures, ignored);
    let find = |n: usize| (ignored..measures.len()).find(|&i| numbers[i] == n && measures[i].repeat_of.is_none());
    let mut out = Vec::new();
    for part in text.split(',') {
        let (a, b) = part.split_once('-').unwrap_or((part, part));
        let (a, b) = (a.trim().parse::<usize>().ok()?, b.trim().parse::<usize>().ok()?);
        if a > b || b > measures.len() {
            return None;
        }
        for n in a..=b {
            out.push(find(n)?);
        }
    }
    Some(out)
}

/// Measure numbers in the form `parse_measures` reads.
pub fn number_list(numbers: &[usize]) -> String {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for &n in numbers {
        match runs.last_mut() {
            Some(run) if run.1 + 1 == n => run.1 = n,
            _ => runs.push((n, n)),
        }
    }
    runs.iter().map(|&(a, b)| if a == b { a.to_string() } else { format!("{a}-{b}") }).collect::<Vec<_>>().join(", ")
}

pub(crate) fn validate(p: &Project) -> Result<(), String> {
    let mut real = HashSet::new();
    let mut copies = HashSet::new();
    for m in &p.measures {
        match m.repeat_of {
            None => {
                real.insert(m.id);
            }
            Some(src) if !real.contains(&src) => return Err(format!("measure {} repeats no earlier measure", m.id)),
            Some(_) => {
                copies.insert(m.id);
            }
        }
    }
    match p.notes.iter().find(|n| copies.contains(&n.start.measure)) {
        Some(n) => Err(format!("note {} is in a copy measure", n.id)),
        None => Ok(()),
    }
}

/// Moves the notes starting in measure `i` to measure `to(i)`, keeping their tick and length.
fn relocate(p: &mut Project, to: impl Fn(usize) -> Option<usize>) {
    let map = TempoMap::new(&p.measures);
    for n in &mut p.notes {
        let start = map.normalise(n.start);
        let Some(target) = map.index_of(start.measure).and_then(&to) else { continue };
        let len = map.pos_to_ticks(n.end).zip(map.pos_to_ticks(start)).map_or(0, |(e, s)| e - s);
        n.start = TimePos::new(p.measures[target].id, start.tick);
        n.end = map.ticks_to_pos(map.pos_to_ticks(n.start).unwrap_or(0) + len);
    }
}

fn starting_in(p: &Project, range: Range<usize>) -> HashSet<u64> {
    let map = TempoMap::new(&p.measures);
    let ids: Vec<u64> = p.notes.iter().filter(|n| map.index_of(map.normalise(n.start).measure).is_some_and(|i| range.contains(&i))).map(|n| n.id).collect();
    p.with_grace_notes(&ids)
}

/// Makes measure `to` (a copy of `from`) the real one.
fn promote(p: &mut Project, from: usize, to: usize) {
    relocate(p, |i| (i == from).then_some(to));
    let (old, new) = (p.measures[from].id, p.measures[to].id);
    for m in p.measures.iter_mut().filter(|m| m.repeat_of == Some(old)) {
        m.repeat_of = Some(new);
    }
    p.measures[from].repeat_of = Some(new);
    p.measures[to].repeat_of = None;
}

/// The first occurrence of every measure is the real one.
fn settle(p: &mut Project) {
    for i in 0..p.measures.len() {
        let Some(src) = p.measures[i].repeat_of else { continue };
        if let Some(from) = p.measures.iter().position(|m| m.id == src).filter(|&from| from > i) {
            promote(p, from, i);
        }
    }
}

/// Moves the content of the measure in slot `from` to slot `to`, those between sliding one slot. Times,
/// tempos and signatures stay with the slots, so the music outside the range keeps its place in the audio.
fn slide(p: &mut Project, from: usize, to: usize) {
    if from == to {
        return;
    }
    let map = TempoMap::new(&p.measures);
    let lengths: Vec<i64> = p.notes.iter().map(|n| map.pos_to_ticks(n.end).zip(map.pos_to_ticks(n.start)).map_or(0, |(e, s)| e - s)).collect();
    let range = from.min(to)..=from.max(to);
    let slots = p.measures[range.clone()].to_vec();
    let moved = &mut p.measures[range];
    if from > to {
        moved.rotate_right(1);
    } else {
        moved.rotate_left(1);
    }
    for (m, slot) in moved.iter_mut().zip(slots) {
        (m.start_sec, m.tempo_bpm, m.time_sig, m.anchored, m.locked) = (slot.start_sec, slot.tempo_bpm, slot.time_sig, slot.anchored, slot.locked);
    }
    let map = TempoMap::new(&p.measures);
    for (n, len) in p.notes.iter_mut().zip(lengths) {
        n.start = map.normalise(n.start);
        n.end = map.ticks_to_pos(map.pos_to_ticks(n.start).unwrap_or(0) + len);
    }
}

/// Empties the `window` measures for copies. Empty ones are used as they are; what is in the way moves
/// only as far as the next empty measures (`Move`) or is dropped.
fn make_room(p: &mut Project, window: Range<usize>, overlap: Option<RepeatOverlap>) -> Result<(), EditError> {
    let taken: HashSet<usize> = {
        let map = TempoMap::new(&p.measures);
        p.notes.iter().filter_map(|x| map.index_of(map.normalise(x.start).measure)).collect()
    };
    let empty = |i: usize| p.measures[i].repeat_of.is_none() && !taken.contains(&i) && copy_count(&p.measures, i) == 0;
    if window.clone().all(empty) {
        return Ok(());
    }
    let spare: Vec<usize> = (window.start..p.measures.len()).filter(|&i| empty(i)).take(window.len()).collect();
    let can_move = spare.len() == window.len();
    match overlap {
        Some(RepeatOverlap::Move) if can_move => {
            for (k, from) in spare.into_iter().enumerate() {
                slide(p, from, window.start + k);
            }
        }
        Some(RepeatOverlap::Overwrite) => {
            // A source keeps its notes for the copies that stay.
            for i in window.clone() {
                let id = p.measures[i].id;
                if let Some(copy) = (0..p.measures.len()).find(|k| !window.contains(k) && p.measures[*k].repeat_of == Some(id)) {
                    promote(p, i, copy);
                }
            }
            let doomed = starting_in(p, window.clone());
            p.remove_note_set(&doomed);
            for m in &mut p.measures[window] {
                m.repeat_of = None;
            }
        }
        _ => return Err(EditError::RepeatConflict { notes: starting_in(p, window).len(), can_move }),
    }
    Ok(())
}

/// Gives the measure at `index` the signature of what is copied onto it.
fn retime(p: &mut Project, index: usize, sig: crate::TimeSignature, fix: SigFix) -> Result<(), EditError> {
    check_unlocked(&p.measures, index)?;
    let m = &mut p.measures[index];
    let old = m.nominal_duration_sec();
    m.time_sig = sig;
    let ratio = m.nominal_duration_sec() / old;
    match fix {
        SigFix::KeepBarlines => {
            let bpm = m.tempo_bpm * ratio;
            if !(MIN_BPM..=MAX_BPM).contains(&bpm) {
                return Err(EditError::InvalidTempo(bpm));
            }
            (m.tempo_bpm, m.anchored) = (bpm, true);
            if let Some(next) = p.measures.get_mut(index + 1) {
                next.anchored = true;
            }
        }
        SigFix::KeepTempo => {
            for m in &mut p.measures[index + 1..] {
                m.start_sec += old * (ratio - 1.0);
            }
        }
    }
    Ok(())
}

/// Gives the copies among `which` notes of their own.
fn materialize(p: &mut Project, which: &[usize]) {
    let ids: HashSet<u64> = which.iter().filter(|&&i| p.measures[i].repeat_of.is_some()).map(|&i| p.measures[i].id).collect();
    let e = expand(p);
    p.notes.extend(e.project.notes.into_iter().filter(|n| ids.contains(&n.start.measure)));
    p.notes.sort_by_key(|n| n.id);
    for m in p.measures.iter_mut().filter(|m| ids.contains(&m.id)) {
        m.repeat_of = None;
    }
    // Links to copies that stay copies have nothing to point at.
    let there: HashSet<u64> = p.notes.iter().map(|n| n.id).collect();
    for n in &mut p.notes {
        if n.link_to.is_some_and(|to| !there.contains(&to)) {
            n.link_to = None;
            if n.technique.is_some_and(Technique::is_link) {
                n.technique = None;
            }
        }
        n.legato = n.legato.filter(|l| there.contains(&l.from));
        n.grace_of = n.grace_of.filter(|g| there.contains(&g.main));
    }
}

/// Settles the copies of measure `index` before it loses its notes.
pub(crate) fn release_copies(p: &mut Project, index: usize, how: Option<SourceCopies>) -> Result<(), EditError> {
    let id = p.measures[index].id;
    let copies: Vec<usize> = (0..p.measures.len()).filter(|&i| p.measures[i].repeat_of == Some(id)).collect();
    match how {
        _ if copies.is_empty() => {}
        None => return Err(EditError::HasCopies { copies: copies.len() }),
        Some(SourceCopies::Expand) => materialize(p, &copies),
        Some(SourceCopies::Clear) => {
            for i in copies {
                p.measures[i].repeat_of = None;
            }
        }
    }
    Ok(())
}

impl Project {
    /// Writes the measures `from` (indices of real ones), `times` over, as copies from `at` on, as far as
    /// the grid goes.
    pub fn copy_measures(&mut self, at: usize, from: &[usize], times: usize, overlap: Option<RepeatOverlap>, sig: Option<SigFix>) -> Result<ProjectEdit, EditError> {
        self.edit_notes(LABEL, |p| {
            check_index(&p.measures, at)?;
            if from.is_empty() || times == 0 || from.iter().any(|&i| p.measures.get(i).is_none_or(|m| m.repeat_of.is_some())) {
                return Err(EditError::InvalidCopy);
            }
            let len = from.len().saturating_mul(times).min(p.measures.len() - at);
            let window = at..at + len;
            if from.iter().any(|i| window.contains(i)) {
                return Err(EditError::CopyOntoSource);
            }
            let plan: Vec<(u64, crate::TimeSignature, bool)> = from.iter().cycle().take(len).map(|&i| &p.measures[i]).map(|m| (m.id, m.time_sig, m.let_ring)).collect();
            if sig.is_none() && window.clone().zip(&plan).any(|(i, (_, s, _))| p.measures[i].time_sig != *s) {
                return Err(EditError::SignatureMismatch);
            }
            make_room(p, window.clone(), overlap)?;
            for (i, &(id, time_sig, let_ring)) in window.zip(&plan) {
                if let Some(fix) = sig.filter(|_| p.measures[i].time_sig != time_sig) {
                    retime(p, i, time_sig, fix)?;
                }
                (p.measures[i].repeat_of, p.measures[i].let_ring) = (Some(id), let_ring);
            }
            let map = TempoMap::new(&p.measures);
            for n in &mut p.notes {
                (n.start, n.end) = (map.normalise(n.start), map.normalise(n.end));
            }
            settle(p);
            Ok(())
        })
    }

    /// Turns the copies among the `count` measures from `at` into measures with notes of their own.
    pub fn expand_copies(&mut self, at: usize, count: usize) -> Result<ProjectEdit, EditError> {
        self.edit_notes("Expand copies", |p| {
            check_index(&p.measures, at)?;
            let which: Vec<usize> = (at..p.measures.len()).take(count).collect();
            materialize(p, &which);
            Ok(())
        })
    }

    /// On a copy: empties the copies among the `count` measures from `at`. On a real measure: empties it,
    /// its own copies as `how` says.
    pub fn clear_measures(&mut self, at: usize, count: usize, how: Option<SourceCopies>) -> Result<ProjectEdit, EditError> {
        self.edit_notes("Clear measures", |p| {
            check_index(&p.measures, at)?;
            if p.measures[at].repeat_of.is_some() {
                for m in p.measures[at..].iter_mut().take(count) {
                    m.repeat_of = None;
                }
            } else {
                release_copies(p, at, how)?;
                let doomed = starting_in(p, at..at + 1);
                p.remove_note_set(&doomed);
            }
            Ok(())
        })
    }
}

/// The project with every copy written out; `origin` maps the ids made for them to the source notes.
pub struct Expanded {
    pub project: Project,
    pub origin: HashMap<u64, u64>,
}

pub fn expand(p: &Project) -> Expanded {
    let mut out = p.clone();
    let mut origin = HashMap::new();
    if p.measures.iter().all(|m| m.repeat_of.is_none()) {
        return Expanded { project: out, origin };
    }
    let map = TempoMap::new(&p.measures);
    let src = sources(&p.measures);
    let index_of = |id: u64| p.notes.iter().find(|n| n.id == id).and_then(|n| map.index_of(map.normalise(n.start).measure));
    let note_measure: HashMap<u64, usize> = p.notes.iter().filter_map(|n| Some((n.id, index_of(n.id)?))).collect();
    let mut by_measure: HashMap<usize, Vec<&Note>> = HashMap::new();
    for n in &p.notes {
        if let Some(&i) = note_measure.get(&n.id) {
            by_measure.entry(i).or_default().push(n);
        }
    }
    let starts: Vec<i64> = p.measures.iter().map(|m| map.pos_to_ticks(TimePos::new(m.id, 0)).unwrap_or(0)).collect();
    let mut next = p.notes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
    let mut ids: HashMap<(usize, u64), u64> = HashMap::new();
    let mut placed = Vec::new();
    for (j, &s) in src.iter().enumerate() {
        for &n in by_measure.get(&s).into_iter().flatten() {
            if j != s && map.normalise(n.start).tick >= map.measure_ticks(j) {
                continue;
            }
            let id = if j == s { n.id } else { next };
            if j != s {
                next += 1;
                origin.insert(id, n.id);
            }
            ids.insert((j, n.id), id);
            placed.push((j, s, n));
        }
    }
    // Whether occurrences `j` and `j + d` are one stretch of music.
    let joined = |j: usize, d: isize| j.checked_add_signed(d).is_some_and(|to| to < src.len() && (j.min(to) + 1..=j.max(to)).all(|i| !is_boundary(&src, i)));
    out.notes = placed
        .into_iter()
        .map(|(j, s, n)| {
            let remap = |target: u64| {
                let d = *note_measure.get(&target)? as isize - s as isize;
                joined(j, d).then(|| ids.get(&(j.checked_add_signed(d)?, target)).copied()).flatten()
            };
            let mut c = n.clone();
            c.id = ids[&(j, n.id)];
            if j != s {
                let start = map.normalise(n.start);
                c.start = TimePos::new(p.measures[j].id, start.tick);
            }
            let (from, to) = (map.pos_to_ticks(n.start).unwrap_or(0), map.pos_to_ticks(n.end).unwrap_or(0));
            let mut room = map.measure_ticks(j) - (from - starts[s]);
            let mut k = 1;
            while to - from > room && joined(j, k as isize) {
                room += map.measure_ticks(j + k);
                k += 1;
            }
            let len = (to - from).min(room);
            if j != s || len < to - from {
                c.end = map.ticks_to_pos(starts[j] + (from - starts[s]) + len);
            }
            if let Some(to) = c.link_to {
                c.link_to = remap(to);
                if c.link_to.is_none() && c.technique.is_some_and(Technique::is_link) {
                    c.technique = None;
                }
            }
            c.legato = c.legato.and_then(|l| Some(crate::LegatoLink { from: remap(l.from)?, ..l }));
            c.grace_of = c.grace_of.and_then(|g| Some(crate::GraceNote { main: remap(g.main)?, ..g }));
            c
        })
        .collect();
    out.notes.sort_by_key(|n| n.id);
    crate::joins::apply_ties(&mut out);
    Expanded { project: out, origin }
}

impl Project {
    /// See `display_numbers`.
    pub fn display_number(&self, index: usize) -> usize {
        display_numbers(&self.measures, self.ignored_head()).get(index).copied().unwrap_or(index + 1)
    }

    /// `pos` in the measure that holds the notes: identity outside copies.
    pub fn to_source(&self, map: &TempoMap, pos: TimePos) -> TimePos {
        let pos = map.normalise(pos);
        match map.index_of(pos.measure).map(|i| (i, source(&self.measures, i))) {
            Some((i, s)) if i != s => TimePos::new(self.measures[s].id, pos.tick.min(map.measure_ticks(s))),
            _ => pos,
        }
    }
}

/// Where the pointer time `sec` of a gesture begun at `anchor` falls on the source measures: a gesture
/// stays within the stretch of measures around the anchor that map the same way (drawing from a copy
/// cannot run into another pass or another kind of copy).
pub fn fold(map: &TempoMap, measures: &[Measure], sec: f64, anchor: f64) -> f64 {
    let Some(i) = map.index_of(map.sec_to_pos(anchor).measure) else { return sec };
    if measures.iter().all(|m| m.repeat_of.is_none()) {
        return sec;
    }
    let src = sources(measures);
    let same = |j: usize| j.checked_sub(src[j]) == i.checked_sub(src[i]);
    let lo = (0..i).rev().take_while(|&j| same(j)).last().unwrap_or(i);
    let hi = (i + 1..measures.len()).take_while(|&j| same(j)).last().unwrap_or(i);
    let bound = |j: usize| map.pos_to_sec(TimePos::new(measures[j].id, map.measure_ticks(j)));
    let mut c = sec;
    if lo > 0 {
        c = c.max(map.measure_start_sec(lo));
    }
    if hi + 1 < measures.len() {
        c = c.min(bound(hi));
    }
    if src[i] == i {
        return c;
    }
    let (j, tick) = if c >= bound(hi) {
        (hi, map.measure_ticks(hi))
    } else {
        let pos = map.sec_to_pos(c);
        (map.index_of(pos.measure).unwrap_or(i), pos.tick)
    };
    map.pos_to_sec(TimePos::new(measures[src[j]].id, tick.min(map.measure_ticks(src[j]))))
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/core/repeat.rs"]
mod tests;
