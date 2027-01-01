//! Repeats and alternate endings on the linear grid.
//!
//! A section is a run of measures with `repeat_pass > 0`. Its real measures hold the notes, its copies
//! point at them with `repeat_of`; `repeat_start` / `repeat_end` sit on the first / last real measure in
//! score order (the order of the written page, a merge of the passes). Which passes play a measure is
//! derived from its occurrences. One level only: a list of sections leaves room for nesting.

use std::collections::{HashMap, HashSet};

use crate::error::EditError;
use crate::model::{Measure, Note, Project, Technique, TimePos};
use crate::tempo::TempoMap;
use crate::ProjectEdit;

pub const MAX_PLAYS: u8 = 16;
const LABEL: &str = "Repeat";

/// Grid indices, both inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Section {
    pub start: usize,
    pub end: usize,
    pub plays: u8,
}

impl Section {
    pub fn contains(&self, index: usize) -> bool {
        (self.start..=self.end).contains(&index)
    }
}

/// What to do with the notes in the way of new copies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepeatOverlap {
    /// Shift them, and all that follow, past the copies.
    Move,
    Overwrite,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Before,
    After,
}

pub fn sections(measures: &[Measure]) -> Vec<Section> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < measures.len() {
        if measures[i].repeat_pass == 0 {
            i += 1;
            continue;
        }
        let (start, mut opened, mut plays, mut top) = (i, false, None, 0);
        while let Some(m) = measures.get(i) {
            let next_section = i > start && (m.repeat_pass < measures[i - 1].repeat_pass || (m.repeat_pass == 1 && m.repeat_start && opened));
            if m.repeat_pass == 0 || next_section {
                break;
            }
            opened |= m.repeat_start;
            plays = plays.or(m.repeat_end);
            top = top.max(m.repeat_pass);
            i += 1;
        }
        out.push(Section { start, end: i - 1, plays: plays.unwrap_or(top) });
    }
    out
}

pub fn section_of(measures: &[Measure], index: usize) -> Option<Section> {
    sections(measures).into_iter().find(|s| s.contains(index))
}

/// The start still waiting for its end.
pub fn open_start(measures: &[Measure]) -> Option<usize> {
    measures.iter().position(|m| m.repeat_start && m.repeat_pass == 0)
}

/// Index of the real measure that measure `index` shows (itself unless it is a copy).
pub fn source(measures: &[Measure], index: usize) -> usize {
    measures[index].repeat_of.and_then(|id| measures[..index].iter().rposition(|m| m.id == id)).unwrap_or(index)
}

fn sources(measures: &[Measure]) -> Vec<usize> {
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

/// The section's real measures in score order.
pub fn members(measures: &[Measure], s: &Section) -> Vec<usize> {
    score_order(measures, s, true)
}

/// `marked`: the measures with the repeat marks open and close the order where the passes leave it open.
/// The editor needs that; a written score must not, since passes edited one by one leave the marks behind.
fn score_order(measures: &[Measure], s: &Section, marked: bool) -> Vec<usize> {
    let src = sources(measures);
    let mut order: Vec<usize> = Vec::new();
    let mut after: HashMap<usize, HashSet<usize>> = HashMap::new();
    for i in s.start..=s.end {
        if !order.contains(&src[i]) {
            order.push(src[i]);
        }
        if i > s.start && measures[i - 1].repeat_pass == measures[i].repeat_pass {
            after.entry(src[i]).or_default().insert(src[i - 1]);
        }
    }
    let first = order.iter().copied().find(|&i| marked && measures[i].repeat_start);
    let last = order.iter().copied().find(|&i| marked && measures[i].repeat_end.is_some()).filter(|&i| Some(i) != first);
    let mut out: Vec<usize> = first.into_iter().collect();
    order.retain(|&i| Some(i) != first && Some(i) != last);
    while !order.is_empty() {
        let ready = order.iter().position(|i| after.get(i).is_none_or(|a| a.iter().all(|b| !order.contains(b))));
        out.push(order.remove(ready.unwrap_or(0)));
    }
    out.extend(last);
    out
}

/// For every measure, the passes that play it (empty outside sections).
pub fn passes(measures: &[Measure]) -> Vec<Vec<u8>> {
    let src = sources(measures);
    let mut by_source: HashMap<usize, Vec<u8>> = HashMap::new();
    for (i, m) in measures.iter().enumerate().filter(|(_, m)| m.repeat_pass > 0) {
        by_source.entry(src[i]).or_default().push(m.repeat_pass);
    }
    src.iter()
        .map(|s| {
            let mut all = by_source.get(s).cloned().unwrap_or_default();
            all.sort_unstable();
            all.dedup();
            all
        })
        .collect()
}

/// How a score without copies writes the repeats: a real measure with its marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Written {
    pub index: usize,
    pub open: bool,
    /// Plays of the repeat closed here, 0 when none.
    pub close: u8,
    /// Bit `k` = plays on pass `k + 1`; 0 = every pass.
    pub ending: u8,
}

/// The real measures in written (score) order with their repeat marks, or `None` when a section cannot
/// be written as one repeat: its passes need no single written order, it has endings beyond pass 8, or
/// its copies stop short of its count.
pub fn compact(measures: &[Measure]) -> Option<Vec<Written>> {
    let all = passes(measures);
    let plain = |index| Written { index, open: false, close: 0, ending: 0 };
    let real = |i: &usize| measures[*i].repeat_of.is_none();
    let (mut out, mut next) = (Vec::new(), 0);
    for s in sections(measures) {
        let order = score_order(measures, &s, false);
        let top = measures[s.start..=s.end].iter().map(|m| m.repeat_pass).max()?;
        let ordered = (1..=top).all(|p| {
            let played = (s.start..=s.end).filter(|&i| measures[i].repeat_pass == p);
            played.map(|i| order.iter().position(|&k| k == source(measures, i))).is_sorted_by(|a, b| a < b)
        });
        let ends = order.iter().any(|&i| all[i].len() < usize::from(s.plays));
        if !ordered || top != s.plays || (ends && s.plays > 8) {
            return None;
        }
        // Two plays close after the first ending; more close once, on the last measure written.
        let close = if s.plays == 2 { *order.iter().rfind(|&&i| all[i].contains(&1))? } else { *order.last()? };
        out.extend((next..s.start).filter(real).map(plain));
        out.extend(order.iter().enumerate().map(|(k, &index)| Written {
            index,
            open: k == 0,
            close: if index == close { s.plays } else { 0 },
            ending: if all[index].len() < usize::from(s.plays) { all[index].iter().fold(0, |m, p| m | 1 << (p - 1)) } else { 0 },
        }));
        next = s.end + 1;
    }
    out.extend((next..measures.len()).filter(real).map(plain));
    // Guitar Pro drops the last pass when it skips the close: the measure after it is written as that pass's ending.
    for k in 0..out.len() {
        let Written { close, ending, .. } = out[k];
        if close > 2 && ending != 0 && ending & 1 << (close - 1) == 0 {
            let after = out.get_mut(k + 1).filter(|w| !w.open)?;
            (after.close, after.ending) = (close, 1 << (close - 1));
            out[k].close = 0;
        }
    }
    Some(out)
}

/// `[1, 2, 3, 5]` as `1-3 5`.
pub fn pass_label(passes: &[u8]) -> String {
    let mut runs: Vec<(u8, u8)> = Vec::new();
    for &p in passes {
        match runs.last_mut() {
            Some(run) if run.1 + 1 == p => run.1 = p,
            _ => runs.push((p, p)),
        }
    }
    runs.iter().map(|&(a, b)| if a == b { a.to_string() } else { format!("{a}-{b}") }).collect::<Vec<_>>().join(" ")
}

/// The number shown for measure `index`, as in the exported score: copies are not counted and show their
/// source's, a section's measures count in written order; the `ignored` leading measures are not numbered.
pub fn display_number(measures: &[Measure], ignored: usize, index: usize) -> usize {
    if index >= measures.len() {
        return (index + 1).saturating_sub(ignored).max(1);
    }
    let src = source(measures, index);
    if src < ignored {
        return 1;
    }
    let real = |r: std::ops::Range<usize>| measures.get(r).map_or(0, |m| m.iter().filter(|m| m.repeat_of.is_none()).count());
    match section_of(measures, src) {
        Some(s) => real(ignored..s.start) + score_order(measures, &s, false).into_iter().filter(|&i| i >= ignored).take_while(|&i| i != src).count() + 1,
        None => real(ignored..src + 1),
    }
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
            Some(_) if m.repeat_start || m.repeat_end.is_some() => return Err(format!("copy measure {} has repeat marks", m.id)),
            Some(_) => {
                copies.insert(m.id);
            }
        }
        if m.repeat_end.is_some_and(|n| !(2..=MAX_PLAYS).contains(&n)) {
            return Err(format!("measure {} has an invalid repeat count", m.id));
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

fn starting_in(p: &Project, range: std::ops::Range<usize>) -> HashSet<u64> {
    let map = TempoMap::new(&p.measures);
    let ids: Vec<u64> = p.notes.iter().filter(|n| map.index_of(map.normalise(n.start).measure).is_some_and(|i| range.contains(&i))).map(|n| n.id).collect();
    p.with_grace_notes(&ids)
}

/// Makes measure `to` (a copy of `from`) the real one.
fn promote(p: &mut Project, from: usize, to: usize) {
    relocate(p, |i| (i == from).then_some(to));
    let (old, new) = (p.measures[from].id, p.measures[to].id);
    let (start, end) = (std::mem::take(&mut p.measures[from].repeat_start), p.measures[from].repeat_end.take());
    for m in p.measures.iter_mut().filter(|m| m.repeat_of == Some(old)) {
        m.repeat_of = Some(new);
    }
    p.measures[from].repeat_of = Some(new);
    let m = &mut p.measures[to];
    (m.repeat_of, m.repeat_start, m.repeat_end) = (None, start, end);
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

/// Puts the markers of a measure that is leaving on its neighbour in score order.
fn hand_over_markers(p: &mut Project, index: usize) {
    let Some(s) = section_of(&p.measures, index) else { return };
    let order = members(&p.measures, &s);
    let Some(at) = order.iter().position(|&i| i == index) else { return };
    let (start, end) = (std::mem::take(&mut p.measures[index].repeat_start), p.measures[index].repeat_end.take());
    if order.len() < 2 {
        return dissolve(p, &s);
    }
    if start {
        p.measures[order[if at == 0 { 1 } else { 0 }]].repeat_start = true;
    }
    if let Some(plays) = end {
        p.measures[order[if at + 1 == order.len() { at - 1 } else { order.len() - 1 }]].repeat_end = Some(plays);
    }
}

/// Readies measure `index` for deletion: a source passes its notes to its first copy, a sole
/// occurrence passes its repeat marks on.
pub(crate) fn detach(p: &mut Project, index: usize) {
    let m = &p.measures[index];
    if m.repeat_of.is_some() {
        return;
    }
    let id = m.id;
    match p.measures.iter().position(|c| c.repeat_of == Some(id)) {
        Some(copy) => promote(p, index, copy),
        None => hand_over_markers(p, index),
    }
}

fn dissolve(p: &mut Project, s: &Section) {
    for m in &mut p.measures[s.start..=s.end] {
        (m.repeat_start, m.repeat_end, m.repeat_of, m.repeat_pass) = (false, None, None, 0);
    }
}

/// Turns the free measures from `at` on into copies of `plan` (source index, pass), as far as they go.
fn fill(p: &mut Project, at: usize, plan: &[(usize, u8)], overlap: Option<RepeatOverlap>) -> Result<(), EditError> {
    let free = p.measures[at..].iter().take_while(|m| m.repeat_pass == 0 && !m.repeat_start).count();
    let k = free.min(plan.len());
    let doomed = starting_in(p, at..at + k);
    if !doomed.is_empty() {
        let map = TempoMap::new(&p.measures);
        let moved: Vec<usize> = p.notes.iter().filter_map(|n| map.index_of(map.normalise(n.start).measure)).filter(|&i| i >= at).collect();
        // Notes must not fall past the grid's end, nor into another repeat's copies.
        let can_move = moved.iter().all(|&i| p.measures.get(i + k).is_some_and(|m| m.repeat_of.is_none()));
        match overlap {
            Some(RepeatOverlap::Overwrite) => p.remove_note_set(&doomed),
            Some(RepeatOverlap::Move) if can_move => relocate(p, |i| (i >= at).then_some(i + k)),
            _ => return Err(EditError::RepeatConflict { notes: doomed.len(), can_move }),
        }
    }
    for (j, &(src, pass)) in plan.iter().take(k).enumerate() {
        let id = p.measures[src].id;
        let m = &mut p.measures[at + j];
        (m.repeat_of, m.repeat_pass) = (Some(id), pass);
    }
    Ok(())
}

fn set_plays(p: &mut Project, s: Section, plays: u8, overlap: Option<RepeatOverlap>) -> Result<(), EditError> {
    let order = members(&p.measures, &s);
    if plays > s.plays {
        let sets = passes(&p.measures);
        let mut common: Vec<usize> = order.iter().copied().filter(|&i| sets[i].iter().filter(|&&q| q <= s.plays).count() == usize::from(s.plays)).collect();
        if common.is_empty() {
            common = order.iter().copied().filter(|&i| sets[i].contains(&s.plays)).collect();
        }
        let plan: Vec<(usize, u8)> = (s.plays + 1..=plays).flat_map(|pass| common.iter().map(move |&i| (i, pass))).collect();
        fill(p, s.end + 1, &plan, overlap)?;
    } else {
        for i in (s.start..=s.end).rev() {
            if p.measures[i].repeat_pass > plays {
                if p.measures[i].repeat_of.is_none() {
                    hand_over_markers(p, i);
                }
                let m = &mut p.measures[i];
                (m.repeat_of, m.repeat_pass) = (None, 0);
            }
        }
    }
    for m in p.measures[s.start..].iter_mut().filter(|m| m.repeat_end.is_some()).take(1) {
        m.repeat_end = Some(plays);
    }
    Ok(())
}

impl Project {
    fn repeat_edit(&mut self, f: impl FnOnce(&mut Project) -> Result<(), EditError>) -> Result<ProjectEdit, EditError> {
        self.edit_notes(LABEL, f)
    }

    /// Opens a repeat at `index`, or removes the open start / the whole repeat there.
    pub fn set_repeat_start(&mut self, index: usize, on: bool) -> Result<ProjectEdit, EditError> {
        self.repeat_edit(|p| {
            crate::measures::check_index(&p.measures, index)?;
            match (on, section_of(&p.measures, index)) {
                (false, Some(s)) => dissolve(p, &s),
                (false, None) => p.measures[index].repeat_start = false,
                (true, None) if open_start(&p.measures).is_none() => p.measures[index].repeat_start = true,
                (true, _) => return Err(EditError::InvalidRepeat),
            }
            Ok(())
        })
    }

    /// Closes the open repeat at `index` with `plays` passes, changes the count of the repeat there,
    /// or (`None`) removes it.
    pub fn set_repeat_end(&mut self, index: usize, plays: Option<u8>, overlap: Option<RepeatOverlap>) -> Result<ProjectEdit, EditError> {
        self.repeat_edit(|p| {
            crate::measures::check_index(&p.measures, index)?;
            if plays.is_some_and(|n| !(2..=MAX_PLAYS).contains(&n)) {
                return Err(EditError::InvalidRepeat);
            }
            match (section_of(&p.measures, index), plays) {
                (Some(s), None) => dissolve(p, &s),
                (Some(s), Some(n)) => set_plays(p, s, n, overlap)?,
                (None, Some(n)) => {
                    let start = open_start(&p.measures).filter(|&s| s <= index && p.measures[s..=index].iter().all(|m| m.repeat_pass == 0)).ok_or(EditError::InvalidRepeat)?;
                    for m in &mut p.measures[start..=index] {
                        m.repeat_pass = 1;
                    }
                    p.measures[index].repeat_end = Some(n);
                    let plan: Vec<(usize, u8)> = (2..=n).flat_map(|pass| (start..=index).map(move |i| (i, pass))).collect();
                    fill(p, index + 1, &plan, overlap)?;
                }
                (None, None) => return Err(EditError::InvalidRepeat),
            }
            Ok(())
        })
    }

    /// Makes the measure at `index` play or not on `pass`, inserting or removing that occurrence.
    pub fn set_pass(&mut self, index: usize, pass: u8, on: bool) -> Result<ProjectEdit, EditError> {
        self.repeat_edit(|p| {
            crate::measures::check_index(&p.measures, index)?;
            let s = section_of(&p.measures, index).filter(|s| (1..=s.plays).contains(&pass)).ok_or(EditError::InvalidRepeat)?;
            let src = source(&p.measures, index);
            let occurrence = (s.start..=s.end).find(|&i| p.measures[i].repeat_pass == pass && source(&p.measures, i) == src);
            match (occurrence, on) {
                (None, true) => {
                    let order = members(&p.measures, &s);
                    let earlier = &order[..order.iter().position(|&i| i == src).unwrap_or(0)];
                    let after = earlier.iter().rev().find_map(|&e| (s.start..=s.end).find(|&i| p.measures[i].repeat_pass == pass && source(&p.measures, i) == e));
                    let at = after.map_or_else(|| (s.start..=s.end).find(|&i| p.measures[i].repeat_pass >= pass).unwrap_or(s.end + 1), |i| i + 1);
                    let (id, sig) = (p.measures[src].id, p.measures[src].time_sig);
                    p.insert_grid(at, Some(sig))?;
                    let m = &mut p.measures[at];
                    (m.repeat_of, m.repeat_pass) = (Some(id), pass);
                    settle(p);
                }
                (Some(at), false) => {
                    let id = p.measures[src].id;
                    let last_of_measure = p.measures.iter().all(|m| m.repeat_of != Some(id));
                    let last_of_pass = p.measures[s.start..=s.end].iter().filter(|m| m.repeat_pass == pass).count() == 1;
                    if last_of_measure || last_of_pass {
                        return Err(EditError::InvalidRepeat);
                    }
                    p.remove_grid(at, false)?;
                }
                _ => {}
            }
            Ok(())
        })
    }

    /// A new empty measure beside `index`, played only on the pass of that occurrence.
    pub fn add_ending(&mut self, index: usize, side: Side) -> Result<ProjectEdit, EditError> {
        self.repeat_edit(|p| {
            crate::measures::check_index(&p.measures, index)?;
            if section_of(&p.measures, index).is_none() {
                return Err(EditError::InvalidRepeat);
            }
            let (pass, src) = (p.measures[index].repeat_pass, p.measures[source(&p.measures, index)].id);
            let at = index + usize::from(side == Side::After);
            p.insert_grid(at, None)?;
            p.measures[at].repeat_pass = pass;
            let Some(src) = p.measures.iter().position(|m| m.id == src) else { return Ok(()) };
            match side {
                Side::Before if p.measures[src].repeat_start => {
                    p.measures[src].repeat_start = false;
                    p.measures[at].repeat_start = true;
                }
                Side::After => p.measures[at].repeat_end = p.measures[src].repeat_end.take(),
                Side::Before => {}
            }
            Ok(())
        })
    }

    /// Deletes the measure at `index` with all its occurrences.
    pub fn remove_ending(&mut self, index: usize, confirmed: bool) -> Result<ProjectEdit, EditError> {
        self.repeat_edit(|p| {
            crate::measures::check_index(&p.measures, index)?;
            let s = section_of(&p.measures, index).ok_or(EditError::InvalidRepeat)?;
            if members(&p.measures, &s).len() < 2 {
                return Err(EditError::InvalidRepeat);
            }
            let src = source(&p.measures, index);
            let notes = starting_in(p, src..src + 1).len();
            if notes > 0 && !confirmed {
                return Err(EditError::NeedsConfirmation { notes });
            }
            let id = p.measures[src].id;
            while let Some(copy) = p.measures.iter().position(|m| m.repeat_of == Some(id)) {
                p.remove_grid(copy, true)?;
            }
            p.remove_grid(src, true)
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
    // Whether the music from occurrence `j` goes on like the source `s` does up to `d` measures away.
    let follows = |j: usize, s: usize, d: isize| {
        (d.min(0)..=d.max(0)).all(|k| j.checked_add_signed(k).zip(s.checked_add_signed(k)).is_some_and(|(a, b)| src.get(a).zip(src.get(b)).is_some_and(|(x, y)| x == y)))
    };
    out.notes = placed
        .into_iter()
        .map(|(j, s, n)| {
            let remap = |target: u64| {
                let d = *note_measure.get(&target)? as isize - s as isize;
                follows(j, s, d).then(|| ids.get(&(j.checked_add_signed(d)?, target)).copied()).flatten()
            };
            let mut c = n.clone();
            c.id = ids[&(j, n.id)];
            if j != s {
                let start = map.normalise(n.start);
                c.start = TimePos::new(p.measures[j].id, start.tick);
            }
            let (from, to) = (map.pos_to_ticks(n.start).unwrap_or(0), map.pos_to_ticks(n.end).unwrap_or(0));
            let mut len = to - from;
            let mut room = map.measure_ticks(j) - (from - starts[s]);
            let mut k = 1;
            while len > room && follows(j, s, k as isize) && j + k < p.measures.len() {
                room += map.measure_ticks(j + k);
                k += 1;
            }
            if j != s {
                len = len.min(room);
                c.end = map.ticks_to_pos(starts[j] + (from - starts[s]) + len);
            } else if len > room {
                c.end = map.ticks_to_pos(from + room);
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
    Expanded { project: out, origin }
}

impl Project {
    pub fn display_number(&self, index: usize) -> usize {
        display_number(&self.measures, self.ignored_head(), index)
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
