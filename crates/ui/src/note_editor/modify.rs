//! Move and resize of existing notes.

use std::collections::{HashMap, HashSet};

use fretscribe_core::{snap_edge, snap_resized, Edge, EditError, GraceKind, Note, NoteTimes, Project, ProjectEdit, Technique, TimePos};

use super::draw::{Pt, Sticky};
use super::EditCtx;
use crate::spectro::{stroke_shapes, GhostGlyph, GhostShape, LinkKind};

#[derive(Clone, Debug, PartialEq)]
pub struct NoteChange {
    pub id: u64,
    pub midi: u8,
    pub start: TimePos,
    pub end: TimePos,
}

fn beats(ctx: &EditCtx, pos: TimePos) -> f64 {
    ctx.tempo.pos_to_beats(pos).unwrap_or(0.0)
}

/// The notes a gesture or command acts on: the ids plus the grace notes that follow them.
pub(crate) fn with_graces(notes: &[Note], ids: &[u64]) -> Vec<u64> {
    let mut seen: HashSet<u64> = ids.iter().copied().collect();
    let strummed: HashSet<u64> = notes.iter().filter_map(|n| n.stroke().map(|g| g.main)).collect();
    // A brush stroke moves as a whole.
    let mains: HashSet<u64> = notes.iter().filter(|n| seen.contains(&n.id)).filter_map(|n| n.stroke().map(|g| g.main)).chain(ids.iter().copied()).collect();
    let graces = notes.iter().filter(|n| n.grace_of.is_some_and(|g| seen.contains(&g.main)));
    let strokes = notes.iter().filter(|n| n.stroke().is_some_and(|g| mains.contains(&g.main)) || (mains.contains(&n.id) && strummed.contains(&n.id)));
    let more: Vec<u64> = graces.chain(strokes).map(|n| n.id).collect();
    let mut all = ids.to_vec();
    all.extend(more.into_iter().filter(|&id| seen.insert(id)));
    all
}

pub(crate) fn shifted(ctx: &EditCtx, note: &Note, delta_beats: f64, delta_midi: i32) -> NoteChange {
    let shift = |p: TimePos| ctx.tempo.beats_to_pos(beats(ctx, p) + delta_beats);
    NoteChange { id: note.id, midi: (i32::from(note.midi) + delta_midi).clamp(0, 127) as u8, start: shift(note.start), end: shift(note.end) }
}

/// Moves the dragged note, and the whole selection with it when it is selected. The dragged note's
/// start snaps; every note keeps its length and links. `grab_offset_sec` is the pointer's distance
/// from the note's start at the press. `shift` keeps the pitches.
pub fn plan_move(grab: u64, selected: &[u64], pointer: Pt, grab_offset_sec: f64, shift: bool, sticky: Sticky, ctx: &EditCtx) -> Option<(Vec<NoteChange>, Sticky)> {
    let notes = &ctx.project.notes;
    let grabbed = ctx.project.note(grab)?;
    let mut ids = if selected.contains(&grab) { selected.to_vec() } else { vec![grab] };
    if ids.len() > 1 {
        let all: HashSet<u64> = ids.iter().copied().collect();
        let followers: HashSet<u64> = notes.iter().filter(|n| n.grace_of.is_some_and(|g| !all.contains(&g.main))).map(|n| n.id).collect();
        ids.retain(|id| !followers.contains(id));
    }
    if let (Some(g), [_]) = (grabbed.grace(), ids.as_slice()) {
        return plan_grace_move(grabbed, g.main, pointer, shift, sticky, ctx);
    }
    let moved: HashSet<u64> = with_graces(notes, &ids).into_iter().collect();
    let others: Vec<Note> = notes.iter().filter(|n| !moved.contains(&n.id)).cloned().collect();

    let raw = ctx.tempo.sec_to_pos(pointer.sec - grab_offset_sec);
    let start = snap_edge(raw, Edge::Start, ctx.tempo, &others, &ctx.opts(sticky));
    let delta_beats = beats(ctx, start) - beats(ctx, grabbed.start);

    let affected: Vec<&Note> = notes.iter().filter(|n| moved.contains(&n.id)).collect();
    let wanted = if shift { 0 } else { pointer.midi.round() as i32 - i32::from(grabbed.midi) };
    let low = affected.iter().map(|n| -i32::from(n.midi)).max().unwrap_or(0);
    let high = affected.iter().map(|n| 127 - i32::from(n.midi)).min().unwrap_or(0);
    let delta_midi = wanted.clamp(low, high.max(low));
    let changes = affected.iter().map(|n| shifted(ctx, n, delta_beats, delta_midi)).collect();
    Some((changes, (Some(start), None)))
}

/// A grace note only sits on the beat or before it: the pointer side of the main note picks the
/// kind, the length is kept and the pitch follows the pointer.
fn plan_grace_move(grace: &Note, main: u64, pointer: Pt, shift: bool, sticky: Sticky, ctx: &EditCtx) -> Option<(Vec<NoteChange>, Sticky)> {
    let main_start = ctx.tempo.pos_to_sec(ctx.project.note(main)?.start);
    let midi = if shift { grace.midi } else { pointer.midi.round().clamp(0.0, 127.0) as u8 };
    if grace.grace_of.is_some_and(|g| g.kind == GraceKind::PreBend) {
        return Some((vec![NoteChange { id: grace.id, midi, start: grace.start, end: grace.end }], sticky));
    }
    let kind = if pointer.sec > main_start { GraceKind::Appoggiatura } else { GraceKind::Acciaccatura };
    let len = ctx.tempo.pos_to_sec(grace.end) - ctx.tempo.pos_to_sec(grace.start);
    let mut scratch = ctx.project.clone();
    scratch.set_grace_timing(grace.id, kind, len).ok()?;
    let timed = scratch.note(grace.id)?;
    Some((vec![NoteChange { id: grace.id, midi, start: timed.start, end: timed.end }], sticky))
}

/// Moves one edge of a note, never closer than a minimal subdivision to the other one. A linked
/// edge drags the edge it is tied to (and stops when that note would be left under a lattice unit);
/// the end of a grace note before the beat and the start of one on the beat do not move.
pub fn plan_resize(note: u64, edge: Edge, pointer_sec: f64, sticky: Sticky, ctx: &EditCtx) -> Option<(NoteChange, Sticky)> {
    let n = ctx.project.note(note)?;
    // Its grace notes follow it, so it does not snap to them.
    let others: Vec<Note> = ctx.project.notes.iter().filter(|o| o.id != note && o.grace_of.is_none_or(|g| g.main != note)).cloned().collect();
    let raw = ctx.tempo.sec_to_pos(pointer_sec);
    // A brush stroke is resized by its end only; a note but the last shows the stroke's duration from the first start.
    let stroke = ctx.project.stroke_group(note);
    if stroke.is_some() && edge == Edge::Start {
        return None;
    }
    let first = stroke.as_ref().filter(|g| g.last() != Some(&note)).and_then(|g| ctx.project.note(g[0])).map_or(n.start, |f| f.start);
    let (fixed, mut change) = match edge {
        Edge::End => (first, NoteChange { id: note, midi: n.midi, start: first, end: n.end }),
        Edge::Start => (n.end, NoteChange { id: note, midi: n.midi, start: n.start, end: n.end }),
    };
    let snapped = snap_resized(edge, raw, fixed, ctx.tempo, &others, &ctx.opts(sticky));
    if locked_edge(n, edge) {
        return None;
    }
    let project = ctx.project;
    let room = fretscribe_core::MIN_PIECE_BEATS;
    let moved = match edge {
        Edge::End => project.outgoing(note).and_then(|(to, _)| project.note(to)).map_or(snapped, |t| min_pos(ctx, snapped, ctx.tempo.beats_to_pos(beats(ctx, t.end) - room))),
        // An on-the-beat grace note moves along instead of holding the start back.
        Edge::Start => project
            .incoming(note)
            .and_then(|(from, _)| project.note(from))
            .filter(|f| fretscribe_core::ties_end(f))
            .map_or(snapped, |f| max_pos(ctx, snapped, ctx.tempo.beats_to_pos(beats(ctx, f.start) + room))),
    };
    let kept = match edge {
        Edge::End => {
            change.end = moved;
            (None, Some(moved))
        }
        Edge::Start => {
            change.start = moved;
            (Some(moved), None)
        }
    };
    Some((change, kept))
}

/// The edge a grace note cannot move: its end before the beat, its start on the beat.
pub(crate) fn locked_edge(n: &Note, edge: Edge) -> bool {
    n.grace().is_some_and(|g| g.kind == GraceKind::PreBend || (g.kind == GraceKind::Acciaccatura) == (edge == Edge::End))
}

fn min_pos(ctx: &EditCtx, a: TimePos, b: TimePos) -> TimePos {
    if beats(ctx, a) <= beats(ctx, b) {
        a
    } else {
        b
    }
}

fn max_pos(ctx: &EditCtx, a: TimePos, b: TimePos) -> TimePos {
    if beats(ctx, a) >= beats(ctx, b) {
        a
    } else {
        b
    }
}

/// A resize as it will apply: a brush stroke lays all its notes out again (nothing when it refuses).
pub fn resized(project: &Project, change: NoteChange) -> Vec<NoteChange> {
    let Some(group) = project.stroke_group(change.id) else { return vec![change] };
    let mut scratch = project.notes_scratch();
    if scratch.resize_stroke(change.id, change.end).is_err() {
        return Vec::new();
    }
    group.iter().filter_map(|&i| scratch.note(i)).map(|n| NoteChange { id: n.id, midi: n.midi, start: n.start, end: n.end }).collect()
}

/// Dashed preview of the changed notes, keeping the links between them; brush strokes look as the editor draws them.
pub fn ghost_of_changes(project: &Project, tempo: &fretscribe_core::TempoMap, changes: &[NoteChange]) -> GhostShape {
    let index: HashMap<u64, usize> = changes.iter().enumerate().map(|(i, c)| (c.id, i)).collect();
    let notes: HashMap<u64, &Note> = project.notes.iter().map(|n| (n.id, n)).collect();
    let mut after = project.notes.clone();
    for n in &mut after {
        if let Some(&i) = index.get(&n.id) {
            (n.start, n.end) = (changes[i].start, changes[i].end);
        }
    }
    let shapes = stroke_shapes(&after, &NoteTimes::build(&after, tempo));
    let span = |start, end| (tempo.pos_to_sec(start), tempo.pos_to_sec(end));
    let glyphs = changes
        .iter()
        .map(|c| {
            let note = notes.get(&c.id);
            let (start_sec, end_sec) = shapes.get(&c.id).copied().unwrap_or_else(|| span(c.start, c.end));
            GhostGlyph {
                midi: c.midi,
                start_sec,
                end_sec,
                link_to: note.and_then(|n| n.link_to.and_then(|to| index.get(&to)).map(|&i| (i, if n.technique == Some(Technique::Bend) { LinkKind::Bend } else { LinkKind::Slide }))),
                legato_from: note.and_then(|n| n.legato).and_then(|l| index.get(&l.from).copied()),
                grace: note.is_some_and(|n| n.grace().is_some()),
                technique: note.and_then(|n| n.technique),
                vibrato: note.is_some_and(|n| n.vibrato),
            }
        })
        .collect();
    GhostShape { glyphs }
}

pub fn is_noop(project: &Project, changes: &[NoteChange]) -> bool {
    changes.iter().all(|c| project.note(c.id).is_some_and(|n| n.midi == c.midi && n.start == c.start && n.end == c.end))
}

/// The changes plus what they do to the same-pitch notes they land on (see
/// `Project::resolve_overlaps`), for the preview. Removed notes are not listed.
pub fn preview_changes(project: &Project, changes: &[NoteChange]) -> Vec<NoteChange> {
    let mut after = project.notes_scratch();
    let own: HashSet<u64> = changes.iter().map(|c| c.id).collect();
    let mut ids: Vec<u64> = changes.iter().map(|c| c.id).collect();
    ids.extend(set_times(&mut after, changes));
    after.resolve_overlaps(&ids);
    let before: HashMap<u64, (u8, TimePos, TimePos)> = project.notes.iter().map(|n| (n.id, (n.midi, n.start, n.end))).collect();
    let cut = after.notes.iter().filter(|n| !own.contains(&n.id) && before.get(&n.id) != Some(&(n.midi, n.start, n.end)));
    changes.iter().cloned().chain(cut.map(|n| NoteChange { id: n.id, midi: n.midi, start: n.start, end: n.end })).collect()
}

/// Applies the changes; the grace notes of a note whose start moved follow it (both ends) unless
/// they are changed too. Returns the ids of the grace notes that followed.
fn set_times(p: &mut Project, changes: &[NoteChange]) -> Vec<u64> {
    let tempo = fretscribe_core::TempoMap::new(&p.measures);
    let beat = |pos| tempo.pos_to_beats(pos).unwrap_or(0.0);
    let changed: HashMap<u64, &NoteChange> = changes.iter().map(|c| (c.id, c)).collect();
    let shifts: HashMap<u64, f64> = p.notes.iter().filter_map(|n| changed.get(&n.id).map(|c| (n.id, beat(c.start) - beat(n.start)))).filter(|s| s.1.abs() > 1e-9).collect();
    let mut followed = Vec::new();
    for n in &mut p.notes {
        if let Some(c) = changed.get(&n.id) {
            (n.midi, n.start, n.end) = (c.midi, c.start, c.end);
        } else if let Some(&by) = n.grace_of.and_then(|g| shifts.get(&g.main)) {
            (n.start, n.end) = (tempo.beats_to_pos(beat(n.start) + by), tempo.beats_to_pos(beat(n.end) + by));
            followed.push(n.id);
        }
    }
    let starts: HashMap<u64, TimePos> = p.notes.iter().map(|n| (n.id, n.start)).collect();
    for n in &mut p.notes {
        let (start, Some(g)) = (n.start, n.grace_of.as_mut().filter(|g| g.kind.is_timed())) else { continue };
        if let Some(&main) = starts.get(&g.main) {
            g.kind = if (beat(start) - beat(main)).abs() < 1e-9 { GraceKind::Appoggiatura } else { GraceKind::Acciaccatura };
        }
    }
    followed
}

/// Applies the changes as one edit; same-pitch notes they land on are cut, split or removed.
pub fn apply_changes(project: &mut Project, changes: &[NoteChange], label: &str) -> Result<ProjectEdit, EditError> {
    project.edit_notes(label, |p| {
        if let Some(c) = changes.iter().find(|c| p.note(c.id).is_none()) {
            return Err(EditError::UnknownNote(c.id));
        }
        let mut ids: Vec<u64> = changes.iter().map(|c| c.id).collect();
        ids.extend(set_times(p, changes));
        p.resolve_overlaps(&ids);
        Ok(())
    })
}

#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/ui/note_editor/modify.rs"]
mod tests;
