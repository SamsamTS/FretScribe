//! Barlines that touch a copy. No note or link crosses one except a tie, kept on the measure to its
//! right (`Measure::ties`). Gestures that may cross run on the expanded project and are written back.

use std::collections::{HashMap, HashSet};

use crate::error::EditError;
use crate::model::{Note, Project, Technique, TimePos};
use crate::repeat::{expand, is_boundary, sources, Expanded};
use crate::tempo::TempoMap;
use crate::ProjectEdit;

/// Start tick of every barline that only ties cross, with the measure on its right.
pub fn boundaries(p: &Project, map: &TempoMap) -> Vec<(usize, i64)> {
    let src = sources(&p.measures);
    (0..src.len()).filter(|&i| is_boundary(&src, i)).map(|i| (i, map.pos_to_ticks(TimePos::new(p.measures[i].id, 0)).unwrap_or(0))).collect()
}

/// The notes a tie of `midi` over the barline at `tick` joins.
fn tied(p: &Project, map: &TempoMap, tick: i64, midi: u8) -> Option<(usize, u64)> {
    let fits = |n: &Note| n.midi == midi && !n.technique.is_some_and(Technique::blocks_links);
    let from = p.notes.iter().position(|n| fits(n) && map.pos_to_ticks(n.end) == Some(tick) && map.pos_to_ticks(n.start).is_some_and(|s| s < tick))?;
    let to = p.notes.iter().find(|n| fits(n) && map.pos_to_ticks(n.start) == Some(tick))?;
    Some((from, to.id))
}

/// Links the notes of the expanded project `out` that are tied over a barline.
pub(crate) fn apply_ties(out: &mut Project) {
    let map = TempoMap::new(&out.measures);
    for (i, tick) in boundaries(out, &map) {
        for midi in out.measures[i].ties.clone() {
            if let Some((from, to)) = tied(out, &map, tick, midi) {
                (out.notes[from].link_to, out.notes[from].technique) = (Some(to), Some(Technique::Tie));
            }
        }
    }
}

/// Drops the ties that no longer join two notes.
pub(crate) fn prune_ties(p: &mut Project) {
    if p.measures.iter().all(|m| m.ties.is_empty()) {
        return;
    }
    let shown = expand(p).project;
    let map = TempoMap::new(&p.measures);
    let bounds: HashMap<usize, i64> = boundaries(p, &map).into_iter().collect();
    for (i, m) in p.measures.iter_mut().enumerate() {
        let tick = bounds.get(&i);
        m.ties.retain(|&midi| tick.is_some_and(|&t| tied(&shown, &map, t, midi).is_some()));
        m.ties.sort_unstable();
        m.ties.dedup();
    }
}

impl Expanded {
    /// The expanded notes as an ordinary project, for a gesture to edit before `Project::write_back`.
    pub fn flat(&self) -> Project {
        let mut p = self.project.clone();
        p.measures.iter_mut().for_each(|m| (m.repeat_of, m.ties) = (None, Vec::new()));
        p
    }
}

impl Project {
    /// Writes back an edit made on the notes of `shown.project` (`after`): each changed note goes to the
    /// source of the measure it is in, split into tied pieces at the barlines only ties cross.
    /// Returns the edit and the project id of every note of `after` that changed.
    pub fn write_back(&mut self, label: &str, shown: &Expanded, after: &Project) -> Result<(ProjectEdit, HashMap<u64, u64>), EditError> {
        self.try_edit(label, |p| write(p, shown, after))
    }
}

fn write(p: &mut Project, shown: &Expanded, after: &Project) -> Result<HashMap<u64, u64>, EditError> {
    let map = TempoMap::new(&p.measures);
    let src = sources(&p.measures);
    let starts: Vec<i64> = p.measures.iter().map(|m| map.pos_to_ticks(TimePos::new(m.id, 0)).unwrap_or(0)).collect();
    let bounds = boundaries(p, &map);
    let ticks = |pos| map.pos_to_ticks(pos).unwrap_or(0);
    let measure_at = |t: i64| starts.partition_point(|&s| s <= t).saturating_sub(1);
    // The barlines after `a`, up to `b`.
    let cuts = |a: i64, b: i64| bounds.iter().filter(move |x| x.1 > a && x.1 <= b).copied().collect::<Vec<_>>();
    let old: HashMap<u64, &Note> = shown.project.notes.iter().map(|n| (n.id, n)).collect();
    let now: HashMap<u64, &Note> = after.notes.iter().map(|n| (n.id, n)).collect();
    let source_id = |id: u64| shown.origin.get(&id).copied().unwrap_or(id);
    let changed: Vec<&Note> = after.notes.iter().filter(|n| old.get(&n.id) != Some(n)).collect();

    // The ties the changed notes had are written again below.
    for n in old.values().filter(|n| now.get(&n.id) != Some(n)) {
        for (i, _) in n.link_to.and_then(|to| old.get(&to)).map_or_else(Vec::new, |to| cuts(ticks(n.start), ticks(to.start))) {
            p.measures[i].ties.retain(|&m| m != n.midi);
        }
    }
    let gone: HashSet<u64> = old.keys().filter(|id| !now.contains_key(id)).map(|&id| source_id(id)).collect();
    p.remove_note_set(&gone);

    // The ids of the pieces of every changed note: the piece where the note was keeps its id.
    let mut next = p.notes.iter().chain(&after.notes).map(|n| n.id).max().unwrap_or(0) + 1;
    let mut ids: HashMap<u64, Vec<u64>> = HashMap::new();
    for n in &changed {
        let (a, b) = (ticks(n.start), ticks(n.end));
        let within = cuts(a, b - 1);
        let keep = old.get(&n.id).map(|o| within.iter().filter(|c| c.1 <= ticks(o.start)).count());
        let pieces = (0..=within.len())
            .map(|k| {
                if keep == Some(k) {
                    source_id(n.id)
                } else {
                    next += 1;
                    next - 1
                }
            })
            .collect();
        ids.insert(n.id, pieces);
    }
    let head = |id: u64| ids.get(&id).map_or_else(|| source_id(id), |v| v[0]);
    let tail = |id: u64| ids.get(&id).and_then(|v| v.last().copied()).unwrap_or_else(|| source_id(id));

    let mut written = Vec::new();
    for &n in &changed {
        let (a, b) = (ticks(n.start), ticks(n.end));
        let within = cuts(a, b - 1);
        let linked = n.link_to.and_then(|to| now.get(&to));
        let over = linked.is_some_and(|to| !cuts(a, ticks(to.start)).is_empty());
        let legato_over = after.notes.iter().any(|m| m.legato.is_some_and(|l| l.from == n.id) && !cuts(a, ticks(m.start)).is_empty());
        let unsplittable = n.grace_of.is_some() || n.technique.is_some_and(|t| t.blocks_links() || (t.is_link() && t != Technique::Tie));
        if legato_over || (over && n.technique != Some(Technique::Tie)) || (!within.is_empty() && unsplittable) {
            return Err(EditError::CrossBoundary);
        }
        let stored = p.notes.iter().find(|x| x.id == source_id(n.id)).cloned();
        let marks: Vec<i64> = std::iter::once(a).chain(within.iter().map(|c| c.1)).chain([b]).collect();
        let pieces = &ids[&n.id];
        for (k, (&id, w)) in pieces.iter().zip(marks.windows(2)).enumerate() {
            let j = measure_at(w[0]);
            let from = starts[src[j]] + (w[0] - starts[j]);
            let mut c = n.clone();
            c.id = id;
            c.start = map.ticks_to_pos(from);
            c.end = map.ticks_to_pos(from + (w[1] - w[0]));
            // A view may show less of a note than it holds.
            if let Some(s) = stored.as_ref().filter(|_| within.is_empty() && old.get(&n.id).is_some_and(|o| o.end == n.end)) {
                c.end = s.end;
            }
            let last = k + 1 == pieces.len();
            c.link_to = c.link_to.filter(|_| last && !over).map(head);
            if c.technique == Some(Technique::Tie) && c.link_to.is_none() {
                c.technique = stored.as_ref().and_then(|s| s.technique).filter(|t| !t.is_link());
            }
            c.legato = c.legato.filter(|_| k == 0).map(|l| crate::LegatoLink { from: tail(l.from), ..l });
            c.grace_of = c.grace_of.map(|g| crate::GraceNote { main: head(g.main), ..g });
            written.push(c);
        }
        for &(i, _) in within.iter().chain(linked.filter(|_| over).map(|to| cuts(a, ticks(to.start))).iter().flatten()) {
            p.measures[i].ties.push(n.midi);
        }
    }
    let placed: Vec<u64> = written.iter().map(|n| n.id).collect();
    p.notes.retain(|n| !placed.contains(&n.id));
    p.notes.extend(written);
    p.notes.sort_by_key(|n| n.id);
    p.resolve_overlaps(&placed);
    Ok(ids.into_iter().map(|(id, v)| (id, v[0])).collect())
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/core/joins.rs"]
mod tests;
