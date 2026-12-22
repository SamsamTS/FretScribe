//! A dead note joined to a real one by a slide only marks where the slide starts or ends: it is not engraved, its time goes to the
//! real note, and the real note carries the mark.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use fretscribe_core::{Note, Technique};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideMark {
    FromBelow,
    FromAbove,
    OutDown,
    OutUp,
}

/// A mark and the id of the dead note it replaces.
pub type Mark = (SlideMark, u64);

pub struct Marked<'a> {
    pub notes: Cow<'a, [Note]>,
    /// By the id of the real note: slides arriving at it, and leaving it.
    pub into: HashMap<u64, Mark>,
    pub out: HashMap<u64, Mark>,
}

pub fn mark_slides(notes: &[Note]) -> Marked<'_> {
    let dead = |n: &Note| n.technique == Some(Technique::Dead);
    let by_id: HashMap<u64, &Note> = notes.iter().map(|n| (n.id, n)).collect();
    let (mut into, mut out): (HashMap<u64, Mark>, HashMap<u64, Mark>) = Default::default();
    for n in notes {
        let Some(other) = n.link_to.and_then(|to| by_id.get(&to).copied()) else { continue };
        match (dead(n), dead(other)) {
            (true, false) => drop(into.insert(other.id, (if n.midi < other.midi { SlideMark::FromBelow } else { SlideMark::FromAbove }, n.id))),
            (false, true) => drop(out.insert(n.id, (if other.midi < n.midi { SlideMark::OutDown } else { SlideMark::OutUp }, other.id))),
            _ => {}
        }
    }
    if into.is_empty() && out.is_empty() {
        return Marked { notes: Cow::Borrowed(notes), into, out };
    }
    let markers: HashSet<u64> = into.values().chain(out.values()).map(|m| m.1).collect();
    let mut kept: Vec<Note> = notes.iter().filter(|n| !markers.contains(&n.id)).cloned().collect();
    for n in &mut kept {
        if let Some((_, d)) = into.get(&n.id).and_then(|m| by_id.get(&m.1).map(|d| (m.0, d))) {
            n.start = d.start;
        }
        if let Some((_, d)) = out.get(&n.id).and_then(|m| by_id.get(&m.1).map(|d| (m.0, d))) {
            (n.end, n.technique, n.link_to) = (d.end, None, None);
        }
    }
    Marked { notes: Cow::Owned(kept), into, out }
}
