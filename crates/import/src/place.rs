//! Puts an import into an existing project.

use std::collections::HashMap;

use fretscribe_core::{next_note_id, recompute_starts, BeatKind, Measure, Project, TempoMap, TimePos, TimeSignature};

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
    p.notes.iter().filter_map(|n| Some(p.measures.iter().position(|m| m.id == n.end.measure)? + usize::from(n.end.tick > 0))).max().unwrap_or(0).max(p.ignored_head())
}

/// Measures are added after the last one when the import is longer; `tempo` off leaves the tempos alone.
/// Measures that are locked keep their tempo and signature.
pub fn place(project: &mut Project, imp: &Project, how: Merge, tempo: bool) {
    let first = if how == Merge::Replace { project.ignored_head() } else { first_free(project) };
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
    for (m, from) in project.measures[first..].iter_mut().zip(&imp.measures) {
        (m.repeat_start, m.repeat_end, m.repeat_pass, m.repeat_of) = (from.repeat_start, from.repeat_end, from.repeat_pass, from.repeat_of.map(|t| measure[&t]));
    }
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
    if !imp.harmony.chord_edits.is_empty() {
        if how == Merge::Replace {
            project.harmony.chord_edits.clear();
        }
        place_chords(project, imp, first);
    }
}

/// A chord name holds until the next one: each main beat of the covered measures gets the one in force.
fn place_chords(project: &mut Project, imp: &Project, first: usize) {
    let offset = project.track(project.source_track).map_or(0.0, |t| t.offset_sec);
    // (measure, quarter beats into it) of a time of the import.
    let at: Vec<(usize, f64, &str)> = imp
        .harmony
        .chord_edits
        .iter()
        .filter_map(|(sec, name)| {
            let k = imp.measures.iter().rposition(|m| m.start_sec <= sec + 1e-6)?;
            Some((k, (sec - imp.measures[k].start_sec) * imp.measures[k].tempo_bpm / 60.0, name.as_str()))
        })
        .collect();
    let tempo = TempoMap::new(&project.measures);
    for k in 0..imp.measures.len() {
        let m = &project.measures[first + k];
        let beats: Vec<f64> = tempo.beat_lines(first + k).into_iter().filter(|l| l.kind != BeatKind::Subdivision).map(|l| l.time_sec).collect();
        for (j, &from) in beats.iter().enumerate() {
            let to = beats.get(j + 1).copied().unwrap_or_else(|| tempo.grid_end_sec(first + k));
            let q = (from - m.start_sec) * m.tempo_bpm / 60.0;
            let chord = at.iter().rev().find(|c| c.0 < k || (c.0 == k && c.1 <= q + 1e-6));
            if let Some(c) = chord {
                project.harmony.set_chord_edit((from - offset, to - offset), Some(c.2.to_owned()));
            }
        }
    }
}
