//! Barlines that touch a copy. Only ties, hammer-ons and pull-offs cross one, kept on the measure to
//! its right (`Measure::joins`). Gestures that may cross run on the expanded project and are written back.

use std::collections::{HashMap, HashSet};

use crate::error::EditError;
use crate::links::LinkType;
use crate::model::{Note, Project, Technique, TimePos};
use crate::repeat::{expand, is_boundary, sources, Expanded};
use crate::tempo::TempoMap;
use crate::tracks::next_note_id;
use crate::ProjectEdit;

/// Start tick of every barline that only joins cross, with the measure on its right.
pub fn boundaries(p: &Project, map: &TempoMap) -> Vec<(usize, i64)> {
    let src = sources(&p.measures);
    (0..src.len()).filter(|&i| is_boundary(&src, i)).map(|i| (i, map.pos_to_ticks(TimePos::new(p.measures[i].id, 0)).unwrap_or(0))).collect()
}

/// The notes a join of the pitches `(a, b)` over the barline at `tick` links.
fn joined(p: &Project, map: &TempoMap, tick: i64, (a, b): (u8, u8)) -> Option<(u64, u64)> {
    let fits = |n: &Note, midi| n.midi == midi && !n.technique.is_some_and(Technique::blocks_links);
    let from = p.notes.iter().find(|n| fits(n, a) && map.pos_to_ticks(n.end) == Some(tick) && map.pos_to_ticks(n.start).is_some_and(|s| s < tick))?;
    let to = p.notes.iter().find(|n| fits(n, b) && map.pos_to_ticks(n.start) == Some(tick))?;
    Some((from.id, to.id))
}

/// Links the notes of the expanded project `out` that join over a barline.
pub(crate) fn apply(out: &mut Project) {
    let map = TempoMap::new(&out.measures);
    for (i, tick) in boundaries(out, &map) {
        for join in out.measures[i].joins.clone() {
            if let Some((from, to)) = joined(out, &map, tick, join) {
                out.write_link(from, to, if join.0 == join.1 { LinkType::Tied } else { LinkType::Legato });
            }
        }
    }
}

/// Drops the joins that no longer link two notes.
pub(crate) fn prune(p: &mut Project) {
    if p.measures.iter().all(|m| m.joins.is_empty()) {
        return;
    }
    let shown = expand(p).project;
    let map = TempoMap::new(&p.measures);
    let bounds: HashMap<usize, i64> = boundaries(p, &map).into_iter().collect();
    for (i, m) in p.measures.iter_mut().enumerate() {
        let tick = bounds.get(&i);
        m.joins.retain(|&join| tick.is_some_and(|&t| joined(&shown, &map, t, join).is_some()));
        m.joins.sort_unstable();
        m.joins.dedup();
    }
}

/// Splits the notes that cross one of the barlines `at` (ticks, ascending) into tied pieces. Returns the
/// technique each head had, and false when a note that cannot be tied was cut off instead.
pub fn split_tied(p: &mut Project, at: &[i64]) -> (HashMap<u64, Option<Technique>>, bool) {
    let map = TempoMap::new(&p.measures);
    let ticks = |pos| map.pos_to_ticks(pos).unwrap_or(0);
    let mut next = next_note_id(p);
    let (mut heads, mut tails, mut pieces, mut whole) = (HashMap::new(), HashMap::new(), Vec::new(), true);
    for n in &mut p.notes {
        let (a, b) = (ticks(n.start), ticks(n.end));
        let cuts: Vec<i64> = at.iter().copied().filter(|&t| t > a && t < b).collect();
        let Some(&first) = cuts.first() else { continue };
        if n.grace_of.is_some() || n.technique.is_some_and(|t| t.blocks_links() || (t.is_link() && t != Technique::Tie)) {
            (n.end, n.link_to, whole) = (map.ticks_to_pos(first), None, false);
            n.technique = n.technique.filter(|t| !t.is_link());
            continue;
        }
        let (link, technique) = (n.link_to, n.technique);
        heads.insert(n.id, technique.filter(|t| *t != Technique::Tie));
        (n.end, n.link_to, n.technique) = (map.ticks_to_pos(first), Some(next), Some(Technique::Tie));
        for (k, &from) in cuts.iter().enumerate() {
            let mut c = n.clone();
            (c.id, c.legato) = (next, None);
            (c.start, c.end) = (map.ticks_to_pos(from), map.ticks_to_pos(cuts.get(k + 1).copied().unwrap_or(b)));
            next += 1;
            if k + 1 < cuts.len() {
                c.link_to = Some(next);
            } else {
                (c.link_to, c.technique) = (link, technique.filter(|t| link.is_some() || *t != Technique::Tie));
            }
            pieces.push(c);
        }
        tails.insert(n.id, next - 1);
    }
    p.notes.extend(pieces);
    for l in p.notes.iter_mut().filter_map(|n| n.legato.as_mut()) {
        l.from = tails.get(&l.from).copied().unwrap_or(l.from);
    }
    (heads, whole)
}

/// In a project whose copies may still hold notes: splits the notes at the boundaries and moves the
/// links that cross one to `Measure::joins`. False when something that cannot cross was cut off.
pub fn cut_at_boundaries(p: &mut Project) -> bool {
    let map = TempoMap::new(&p.measures);
    let bounds = boundaries(p, &map);
    let (heads, mut whole) = split_tied(p, &bounds.iter().map(|x| x.1).collect::<Vec<_>>());
    let ticks = |pos| map.pos_to_ticks(pos).unwrap_or(0);
    let notes: HashMap<u64, (i64, u8)> = p.notes.iter().map(|n| (n.id, (ticks(n.start), n.midi))).collect();
    let across = |a: i64, b: i64| bounds.iter().find(|x| x.1 > a && x.1 <= b).map(|x| x.0);
    p.measures.iter_mut().for_each(|m| m.joins.clear());
    for n in &mut p.notes {
        let start = ticks(n.start);
        if let Some((i, midi)) = n.legato.and_then(|l| notes.get(&l.from)).and_then(|&(a, midi)| Some((across(a, start)?, midi))) {
            p.measures[i].joins.push((midi, n.midi));
            n.legato = None;
        }
        if let Some((i, midi)) = n.link_to.and_then(|to| notes.get(&to)).and_then(|&(b, midi)| Some((across(start, b)?, midi))) {
            if n.technique == Some(Technique::Tie) {
                p.measures[i].joins.push((n.midi, midi));
            } else {
                whole = false;
            }
            n.link_to = None;
            n.technique = heads.get(&n.id).copied().unwrap_or_else(|| n.technique.filter(|t| !t.is_link()));
        }
    }
    whole
}

impl Expanded {
    /// The expanded notes as an ordinary project, for a gesture to edit before `Project::write_back`.
    pub fn flat(&self) -> Project {
        let mut p = self.project.clone();
        p.measures.iter_mut().for_each(|m| (m.repeat_of, m.joins) = (None, Vec::new()));
        p
    }
}

impl Project {
    /// Writes back an edit made on the notes of `shown.flat()` (`after`): each changed note goes to the
    /// source of the measure it is in, cut into tied pieces at the boundaries.
    pub fn write_back(&mut self, label: &str, shown: &Expanded, after: &Project) -> Result<ProjectEdit, EditError> {
        self.edit_notes(label, |p| write(p, shown, after))
    }
}

fn write(p: &mut Project, shown: &Expanded, after: &Project) -> Result<(), EditError> {
    let mut full = after.clone();
    full.measures.clone_from(&p.measures);
    if !cut_at_boundaries(&mut full) {
        return Err(EditError::CrossBoundary);
    }
    let map = TempoMap::new(&p.measures);
    let src = sources(&p.measures);
    let starts: Vec<i64> = p.measures.iter().map(|m| map.pos_to_ticks(TimePos::new(m.id, 0)).unwrap_or(0)).collect();
    let ticks = |pos| map.pos_to_ticks(pos).unwrap_or(0);
    let old: HashMap<u64, &Note> = shown.project.notes.iter().map(|n| (n.id, n)).collect();
    let same: HashSet<u64> = after.notes.iter().filter(|n| old.get(&n.id) == Some(n)).map(|n| n.id).collect();
    let source_id = |id: u64| shown.origin.get(&id).copied().unwrap_or(id);
    let there: HashSet<u64> = full.notes.iter().map(|n| n.id).collect();
    p.remove_note_set(&old.keys().filter(|id| !there.contains(id)).map(|&id| source_id(id)).collect());

    let mut written = Vec::new();
    for mut c in full.notes.into_iter().filter(|n| !same.contains(&n.id)) {
        let was = old.get(&c.id);
        let stored = p.notes.iter().find(|x| x.id == source_id(c.id));
        let (a, b) = (ticks(c.start), ticks(c.end));
        let j = starts.partition_point(|&s| s <= a).saturating_sub(1);
        let from = starts[src[j]] + (a - starts[j]);
        // A view may show less of a note than it holds.
        let kept = stored.filter(|_| was.is_some_and(|o| o.end == c.end)).map(|s| s.end);
        // Nor does it show the technique a join hides.
        if c.technique.is_none() && was.is_some_and(|o| o.technique == Some(Technique::Tie)) {
            c.technique = stored.and_then(|s| s.technique).filter(|t| !t.is_link());
        }
        (c.start, c.end) = (map.ticks_to_pos(from), kept.unwrap_or_else(|| map.ticks_to_pos(from + b - a)));
        c.id = source_id(c.id);
        c.link_to = c.link_to.map(source_id);
        c.legato = c.legato.map(|l| crate::LegatoLink { from: source_id(l.from), ..l });
        c.grace_of = c.grace_of.map(|g| crate::GraceNote { main: source_id(g.main), ..g });
        written.push(c);
    }
    for (m, full) in p.measures.iter_mut().zip(full.measures) {
        m.joins = full.joins;
    }
    let placed: Vec<u64> = written.iter().map(|n| n.id).collect();
    p.notes.retain(|n| !placed.contains(&n.id));
    p.notes.extend(written);
    p.notes.sort_by_key(|n| n.id);
    p.resolve_overlaps(&placed);
    Ok(())
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/core/joins.rs"]
mod tests;
