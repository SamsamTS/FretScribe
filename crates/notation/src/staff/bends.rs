//! A bend's landing note only says where the bend goes and how long it takes: it is not engraved, its time goes to the bending
//! note, which carries the span and goes on with the landing note's own link.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use fretscribe_core::{Note, Technique, TempoMap};

#[derive(Clone, Debug, PartialEq)]
pub struct BendSpan {
    pub semis: i32,
    /// Where the move ends, as a share of the merged note: the bending note's length over both lengths.
    pub pct: f64,
    /// The amount shown over an upward bend ("1/2", "full", ...).
    pub label: Option<String>,
}

pub struct Merged<'a> {
    pub notes: Cow<'a, [Note]>,
    /// By the id of the bending note.
    pub spans: HashMap<u64, BendSpan>,
}

/// Merges every bend whose landing note does not bend on, when the two notes are adjacent.
pub fn merge_bends<'a>(notes: &'a [Note], tempo: &TempoMap, label: impl Fn(i32) -> Option<String>) -> Merged<'a> {
    let by_id: HashMap<u64, &Note> = notes.iter().map(|n| (n.id, n)).collect();
    let held: HashSet<u64> = notes.iter().filter_map(|n| n.grace_of.map(|g| g.main)).collect();
    let ticks = |p| tempo.pos_to_ticks(p);
    let (mut spans, mut gone): (HashMap<u64, BendSpan>, HashMap<u64, u64>) = Default::default();
    for a in notes.iter().filter(|a| a.technique == Some(Technique::Bend) && a.grace_of.is_none()) {
        let Some(b) = a.link_to.and_then(|to| by_id.get(&to).copied()) else { continue };
        let (Some(start), Some(mid), Some(end), Some(from)) = (ticks(a.start), ticks(b.start), ticks(b.end), ticks(a.end)) else { continue };
        if b.technique == Some(Technique::Bend) || b.grace_of.is_some() || held.contains(&b.id) || (mid - from).abs() > 1 || end <= start {
            continue;
        }
        let semis = i32::from(b.midi) - i32::from(a.midi);
        spans.insert(a.id, BendSpan { semis, pct: 100.0 * (mid - start) as f64 / (end - start) as f64, label: label(semis) });
        gone.insert(b.id, a.id);
    }
    if gone.is_empty() {
        return Merged { notes: Cow::Borrowed(notes), spans };
    }
    let mut kept: Vec<Note> = notes.iter().filter(|n| !gone.contains_key(&n.id)).cloned().collect();
    for n in &mut kept {
        if let Some(b) = spans.get(&n.id).and(n.link_to).and_then(|to| by_id.get(&to)) {
            (n.end, n.technique, n.link_to) = (b.end, b.technique, b.link_to);
        }
        if let Some(l) = n.legato.as_mut().filter(|l| gone.contains_key(&l.from)) {
            l.from = gone[&l.from];
        }
    }
    Merged { notes: Cow::Owned(kept), spans }
}
