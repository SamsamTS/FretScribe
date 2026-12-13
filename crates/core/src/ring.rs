//! Let ring is derived data: where a note keeps sounding, never stored (like rests).

use std::collections::{HashMap, HashSet};

use crate::model::{Project, Technique, TimePos};
use crate::tempo::TempoMap;

/// Ring end of every note that starts in a let-ring measure, is not grace, dead or palm-muted, has a string
/// and ends its chain: the earlier of the barline (the nominal end for the last measure) and the next note on
/// the same string, never before the note's own end. Notated durations are not changed.
pub fn ring_ends(project: &Project) -> HashMap<u64, TimePos> {
    let map = TempoMap::new(&project.measures);
    let sec = |pos| map.pos_to_sec(pos);
    let legato_sources: HashSet<u64> = project.notes.iter().filter_map(|n| n.legato.map(|l| l.from)).collect();
    // The note starts of each string, in time order.
    let mut strings: HashMap<u8, Vec<(f64, TimePos)>> = HashMap::new();
    for n in &project.notes {
        if let Some((string, _)) = n.string_fret {
            strings.entry(string).or_default().push((sec(n.start), n.start));
        }
    }
    strings.values_mut().for_each(|starts| starts.sort_by(|a, b| a.0.total_cmp(&b.0)));
    let mut ends = HashMap::new();
    for n in &project.notes {
        let Some((string, _)) = n.string_fret else { continue };
        let Some(index) = map.index_of(n.start.measure).filter(|&i| project.measures[i].let_ring) else { continue };
        if n.grace().is_some() || matches!(n.technique, Some(Technique::Dead | Technique::PalmMute)) || n.link_to.is_some() || legato_sources.contains(&n.id) {
            continue;
        }
        let barline = match project.measures.get(index + 1) {
            Some(next) => TimePos::new(next.id, 0),
            None => TimePos::new(project.measures[index].id, map.measure_ticks(index)),
        };
        let starts = &strings[&string];
        let at = sec(n.start);
        let next_start = starts.get(starts.partition_point(|s| s.0 <= at)).map(|s| s.1);
        let ring = next_start.filter(|&s| sec(s) < sec(barline)).unwrap_or(barline);
        ends.insert(n.id, if sec(ring) < sec(n.end) { n.end } else { ring });
    }
    ends
}

/// `ring_ends` in seconds (empty, and cheap, when no measure has let ring).
pub fn ring_end_secs(project: &Project) -> HashMap<u64, f64> {
    if !project.measures.iter().any(|m| m.let_ring) {
        return HashMap::new();
    }
    let map = TempoMap::new(&project.measures);
    ring_ends(project).into_iter().map(|(id, pos)| (id, map.pos_to_sec(pos))).collect()
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/core/ring.rs"]
mod tests;
