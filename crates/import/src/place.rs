//! Puts an import into an existing project.

use std::collections::HashMap;

use fretscribe_core::{next_note_id, recompute_starts, Measure, Project, TimePos, TimeSignature};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Merge {
    /// The project's notes go; the grid and the tuning follow the import.
    #[default]
    Replace,
    /// The notes start in the first measure after the last note.
    Append,
}

/// Index of the first measure no note reaches into.
pub fn first_free(p: &Project) -> usize {
    p.notes.iter().filter_map(|n| Some(p.measures.iter().position(|m| m.id == n.end.measure)? + usize::from(n.end.tick > 0))).max().unwrap_or(0)
}

/// Measures are added after the last one when the import is longer; `tempo` off leaves the tempos alone.
/// Measures that are locked keep their tempo and signature.
pub fn place(project: &mut Project, imp: &Project, how: Merge, tempo: bool) {
    let first = if how == Merge::Replace { 0 } else { first_free(project) };
    if how == Merge::Replace {
        project.notes.clear();
        (project.tuning, project.capo) = (imp.tuning.clone(), imp.capo);
    }
    while project.measures.len() < first + imp.measures.len() {
        let (bpm, sig) = project.measures.last().map_or((120.0, TimeSignature::COMMON), |m| (m.tempo_bpm, m.time_sig));
        project.measures.push(Measure::new(project.next_measure_id, 0.0, bpm, sig));
        project.next_measure_id += 1;
    }
    for (m, from) in project.measures[first..].iter_mut().zip(&imp.measures).filter(|(m, _)| !m.locked) {
        let tempo = if tempo { from.tempo_bpm } else { m.tempo_bpm };
        if (m.time_sig, m.tempo_bpm) != (from.time_sig, tempo) {
            (m.time_sig, m.tempo_bpm, m.anchored) = (from.time_sig, tempo, false);
        }
        m.let_ring = from.let_ring;
    }
    recompute_starts(&mut project.measures, first);

    let measure: HashMap<u64, u64> = imp.measures.iter().zip(&project.measures[first..]).map(|(a, b)| (a.id, b.id)).collect();
    let base = next_note_id(project);
    let id: HashMap<u64, u64> = imp.notes.iter().zip(base..).map(|(n, new)| (n.id, new)).collect();
    let at = |p: TimePos| TimePos::new(measure[&p.measure], p.tick);
    for n in &imp.notes {
        let mut n = n.clone();
        n.id = id[&n.id];
        (n.start, n.end) = (at(n.start), at(n.end));
        n.link_to = n.link_to.map(|t| id[&t]);
        if let Some(l) = &mut n.legato {
            l.from = id[&l.from];
        }
        if let Some(g) = &mut n.grace_of {
            g.main = id[&g.main];
        }
        project.notes.push(n);
    }
}
