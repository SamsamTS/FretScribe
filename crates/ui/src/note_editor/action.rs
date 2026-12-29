//! Every editing command as one enum; the track head buttons and the keymap only produce these.

use fretscribe_core::{
    min_subdivision_beats, step_on_grid, EditError, GraceError, GraceKind, LinkChange, LinkReport, LinkType, Note, Project, ProjectEdit, SnapGrid, StrokeError, Technique, TempoMap, MAX_FRET,
};
use fretscribe_notation::tab::{harmonic_candidates, TabOptions};
use std::collections::HashSet;
use thiserror::Error;

use super::clip::Clipboard;
use super::modify::{shifted, with_graces};
use super::select::{time_order, Selection};
use super::EditCtx;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteAction {
    Delete {
        bridge: bool,
    },
    Duplicate,
    Transpose(i8),
    Nudge {
        steps: i32,
    },
    /// Moves by whole quarter-note beats.
    NudgeBeat(i8),
    Resize {
        steps: i32,
    },
    LinkSelection,
    UnlinkSelection,
    CycleLinkType,
    /// On a main note: starts the grace note quick entry; on grace notes: cycles their kind.
    Grace,
    /// Turns each selected note that links to a main note into an acciaccatura of it, and each selected grace note back
    /// into a regular note.
    ToGrace,
    /// Makes a brush stroke of the selected notes (down, on the beat), or flips the direction of the strokes.
    CycleBrush,
    /// Flips selected brush strokes between starting on the beat and ending on it.
    FlipStrokeTiming,
    /// Flips selected grace notes between before the beat and on the beat (the main note's start moves).
    FlipGraceTiming,
    /// Links the selection as hammer-on / pull-off, moving and locking strings when needed.
    ForceLegato,
    /// Slide into the selected notes: legato slide, shift slide, none.
    CycleSlide,
    SetString(Option<u8>),
    /// Locks on the string numbered from the highest one (1 = high e); fails past the tuning's size.
    SetStringFromTop(u8),
    OpenExactEdit,
    SelectAll,
    SelectNext {
        extend: bool,
    },
    SelectPrevious {
        extend: bool,
    },
    /// Starts the link drawing mode (UI state only).
    LinkHover,
    /// Sets the technique on every eligible selected note, or clears it when they all have it.
    ToggleDead,
    /// Cycles natural, pinch, none (plain notes start with natural when their pitch has a node).
    CycleHarmonic,
    /// Tap, slap, pop, none.
    CycleSlap,
    TogglePalmMute,
    /// Let ring on the measures of the selected notes (else under the pointer, else at the playhead); `propagate`
    /// also extends the change to the following measures that had the same old value. Handled by the editor.
    ToggleLetRing {
        propagate: bool,
    },
    ToggleVibrato,
    /// Ghost note (in parentheses, played softly): on every eligible selected note, or cleared when they all have it.
    ToggleGhost,
    /// Bend (B): draws a bend from one plain note; else cycles bend link, pre-bend + link, off (one note with a pre-bend: off).
    Bend,
    /// Enters or leaves "Edit measures": handled by the app.
    EditMeasures,
    /// Clipboard commands: handled by the editor, which owns the clipboard (`apply` ignores them).
    Copy,
    Cut,
    Paste,
}

#[derive(Debug, Error, PartialEq)]
pub enum ActionError {
    #[error("select a note first")]
    EmptySelection,
    #[error("the pitch would leave the MIDI range")]
    OutOfRange,
    #[error("no placement on that string")]
    NoPlacement,
    #[error(transparent)]
    Edit(#[from] EditError),
}

#[derive(Debug, Default)]
pub struct Applied {
    pub edit: Option<ProjectEdit>,
    pub selection: Option<Selection>,
    pub message: Option<String>,
    pub open_exact: Option<u64>,
    pub link_hover: bool,
    /// A single plain note: the editor starts drawing a bend from it.
    pub bend_draw: Option<u64>,
    /// Main note whose grace entry should start.
    pub grace_entry: Option<u64>,
    /// Notes whose links or pitches changed, for the tab solver to re-run on.
    pub affected: Vec<u64>,
}

pub(crate) fn type_name(kind: LinkType) -> &'static str {
    match kind {
        LinkType::Slide => "Slide",
        LinkType::ShiftSlide => "Shift slide",
        LinkType::Bend => "Bend",
        LinkType::Legato => "Legato",
        LinkType::Tied => "Tie",
        LinkType::Dashed => "No link",
    }
}

fn edited(edit: ProjectEdit, affected: Vec<u64>) -> Applied {
    Applied { edit: Some(edit), affected, ..Applied::default() }
}

/// Runs a linking operation as one undo step; nothing linked gives no edit, only the report.
fn link_edit(project: &mut Project, ids: Vec<u64>, label: &str, run: impl FnOnce(&mut Project, &[u64]) -> LinkReport) -> Result<Applied, ActionError> {
    let mut report = LinkReport::default();
    let edit = project.edit_notes(label, |p| {
        report = run(p, &ids);
        Ok(())
    })?;
    let mut message = format!("{} linked", report.linked);
    if let Some((_, _, why)) = report.skipped.first() {
        message.push_str(&format!(", {} skipped: {why}", report.skipped.len()));
    }
    let linked = report.linked > 0;
    if !linked {
        edit.undo(project);
    }
    Ok(Applied { edit: linked.then_some(edit), message: Some(message), affected: if linked { ids } else { Vec::new() }, ..Applied::default() })
}

/// The notes a link button acts on: the ones after the first of several, or the single note itself.
fn link_targets(ids: &[u64]) -> &[u64] {
    if ids.len() > 1 {
        &ids[1..]
    } else {
        ids
    }
}

/// None, legato slide, shift slide, none: from the state of the first target, every slide into the targets changes.
fn cycle_slide(project: &mut Project, ids: Vec<u64>) -> Result<Applied, ActionError> {
    let slide_into = |p: &Project, t: u64| p.incoming(t).filter(|l| matches!(l.1, LinkType::Slide | LinkType::ShiftSlide));
    let targets = link_targets(&ids);
    let next = match targets.first().and_then(|&t| slide_into(project, t)).map(|l| l.1) {
        None => return link_edit(project, ids, "Slide", |p, ids| p.link_selection_as(ids, LinkType::Slide)),
        Some(LinkType::Slide) => Some(LinkType::ShiftSlide),
        Some(_) => None,
    };
    let sources: Vec<u64> = targets.iter().filter_map(|&t| slide_into(project, t).map(|l| l.0)).collect();
    let edit = project.edit_notes(next.map_or("Remove slide", type_name), |p| {
        sources.iter().for_each(|&s| {
            p.unlink(s);
        });
        if let Some(kind) = next {
            p.link_selection_as(&ids, kind);
        }
        Ok(())
    })?;
    Ok(Applied { message: Some(next.map_or("No slide", type_name).to_owned()), ..edited(edit, ids) })
}

/// Adds the pre-bend of `id` as its own edit (the editor's second B while drawing a bend).
pub(crate) fn add_pre_bend_edit(project: &mut Project, id: u64) -> Result<Applied, ActionError> {
    let mut result = Ok(());
    let edit = project.edit_notes("Pre-bend", |p| {
        result = p.add_pre_bend(id, None).map(drop);
        Ok(())
    })?;
    match result {
        Ok(()) => Ok(edited(edit, vec![id])),
        Err(e) => {
            edit.undo(project);
            Ok(Applied { message: Some(format!("Pre-bend: {e}")), ..Applied::default() })
        }
    }
}

/// The B key on one or two selected notes (`ids` in time order): the bend link goes none, link, link + pre-bend, none.
fn cycle_bend(project: &mut Project, ids: &[u64]) -> Result<Applied, ActionError> {
    let (from, to) = match *ids {
        [a] => (a, None),
        [a, b] => (a, Some(b)),
        _ => return Ok(Applied { message: Some("Bend: select one or two notes".to_owned()), ..Applied::default() }),
    };
    let linked = project.outgoing(from).filter(|l| l.1 == LinkType::Bend).is_some_and(|l| to.is_none_or(|t| l.0 == t));
    let pre = project.pre_bend_of(from).is_some();
    if to.is_none() && !linked && !pre {
        return Ok(Applied { bend_draw: Some(from), ..Applied::default() });
    }
    // The states (link, pre-bend) to try, in order, from the current one.
    let order: Vec<(bool, bool)> = match (linked, pre, to.is_some()) {
        (true, true, _) | (false, _, false) => vec![(false, false)],
        (true, false, _) => vec![(true, true), (false, false)],
        (false, false, true) => vec![(true, false), (true, true), (false, false)],
        (false, true, true) => vec![(true, true), (true, false), (false, false)],
    };
    let reachable = |&(l, p): &(bool, bool)| (!l || linked || to.is_some_and(|t| project.can_link(from, t, LinkType::Bend).is_ok())) && (!p || pre || project.can_pre_bend(from));
    let Some(&(l, p)) = order.iter().find(|s| reachable(s)) else { return Ok(Applied::default()) };
    let edit = project.edit_notes("Bend", |proj| {
        if linked && !l {
            proj.unlink(from);
        }
        if l && !linked {
            if let Some(t) = to {
                let _ = proj.link_notes(from, t, LinkType::Bend);
            }
        }
        if pre && !p {
            proj.remove_pre_bend(from);
        }
        if p && !pre {
            let _ = proj.add_pre_bend(from, None);
        }
        Ok(())
    })?;
    Ok(edited(edit, ids.to_vec()))
}

/// Whether `n` can take `technique`: harmonic notes need to be link-free and a dead note only takes slides
/// (to a note that is not dead, and it drops its grace connectors itself); palm mute only excludes another technique.
fn can_take(p: &Project, n: &Note, technique: Technique) -> bool {
    let is_grace = |id| p.note(id).is_some_and(|n| n.grace().is_some());
    let dead = |id| p.note(id).is_some_and(|n| n.technique == Some(Technique::Dead));
    let slide_end = |l: Option<(u64, LinkType)>| l.is_none_or(|(other, kind)| matches!(kind, LinkType::Slide | LinkType::ShiftSlide) && !dead(other));
    match technique {
        Technique::Dead => {
            (n.grace().is_some() || slide_end(p.outgoing(n.id))) && p.incoming(n.id).is_none_or(|(from, kind)| is_grace(from) || slide_end(Some((from, kind)))) && p.pre_bend_of(n.id).is_none()
        }
        t if t.blocks_links() => n.grace_of.is_none() && p.outgoing(n.id).is_none() && p.incoming(n.id).is_none() && p.pre_bend_of(n.id).is_none(),
        t => n.technique.is_none_or(|own| own == t || own.is_slap() && t.is_slap()),
    }
}

/// The selected notes that can take `technique`.
fn eligible(project: &Project, ids: &[u64], technique: Technique) -> Vec<Note> {
    let set: HashSet<u64> = ids.iter().copied().collect();
    selected(&project.notes, &set).filter(|n| can_take(project, n, technique)).cloned().collect()
}

/// Sets `technique` (or `None`) on `notes` in one undo step; the message mentions the `ids` that were skipped.
fn set_technique(project: &mut Project, notes: &[Note], technique: Option<Technique>, label: &str, skipped: usize, retab: bool) -> Result<Applied, ActionError> {
    let changed: Vec<u64> = notes.iter().map(|n| n.id).collect();
    // The grace notes whose connector a change of the dead state affects.
    let dead = technique == Some(Technique::Dead) || notes.iter().any(|n| n.technique == Some(Technique::Dead));
    let graces: Vec<u64> = project.notes.iter().filter(|n| dead && n.grace().is_some_and(|g| changed.contains(&n.id) || changed.contains(&g.main))).map(|n| n.id).collect();
    let edit = project.edit_notes(label, |p| {
        // Before the technique is set: unlinking clears it.
        if technique == Some(Technique::Dead) {
            graces.iter().for_each(|&id| {
                p.unlink(id);
            });
        }
        for n in p.notes.iter_mut().filter(|n| changed.contains(&n.id)) {
            n.technique = technique;
            n.vibrato &= technique != Some(Technique::Dead);
            n.string_fret = n.string_fret.filter(|_| n.locked_fret || !retab);
        }
        if technique != Some(Technique::Dead) {
            for &id in &graces {
                // Stays dashed when no other link fits.
                let _ = p.set_grace_link(id, p.default_grace_link(id));
            }
        }
        Ok(())
    })?;
    let message = skipped_message(skipped);
    Ok(Applied { edit: Some(edit), message, affected: if retab { changed } else { Vec::new() }, ..Applied::default() })
}

/// Toggle: clears the technique when every eligible note has it, else sets it on all of them.
fn toggle_technique(project: &mut Project, ids: Vec<u64>, technique: Technique, label: &str, retab: bool) -> Result<Applied, ActionError> {
    let notes = eligible(project, &ids, technique);
    if notes.is_empty() {
        return Ok(Applied { message: Some(format!("{label}: no eligible note")), ..Applied::default() });
    }
    let on = (!notes.iter().all(|n| n.technique == Some(technique))).then_some(technique);
    set_technique(project, &notes, on, label, ids.len() - notes.len(), retab)
}

/// Every note but a dead one can have vibrato.
/// Toggles a boolean note field (all set means clear, else set) on the selected notes `skip` does not refuse.
fn toggle_flag(project: &mut Project, ids: Vec<u64>, label: &str, skip: fn(&Note) -> bool, flag: fn(&mut Note) -> &mut bool) -> Result<Applied, ActionError> {
    let set: HashSet<u64> = ids.iter().copied().collect();
    let eligible: HashSet<u64> = selected(&project.notes, &set).filter(|n| !skip(n)).map(|n| n.id).collect();
    if eligible.is_empty() {
        return Ok(Applied { message: Some(format!("{label}: no eligible note")), ..Applied::default() });
    }
    let edit = project.edit_notes(label, |p| {
        let on = !selected_mut(&mut p.notes, &eligible).all(|n| *flag(n));
        selected_mut(&mut p.notes, &eligible).for_each(|n| *flag(n) = on);
        Ok(())
    })?;
    Ok(Applied { edit: Some(edit), message: skipped_message(ids.len() - eligible.len()), ..Applied::default() })
}

/// Runs `run` on each id in one undo step; the notes it refuses are skipped with the first reason as hint.
fn per_note(project: &mut Project, ids: Vec<u64>, label: &str, done: &str, mut run: impl FnMut(&mut Project, u64) -> Result<Option<&'static str>, GraceError>) -> Result<Applied, ActionError> {
    let (mut changed, mut notes, mut skipped, mut hints) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let edit = project.edit_notes(label, |p| {
        for &id in &ids {
            match run(p, id) {
                Ok(hint) => {
                    changed.push(id);
                    hints.extend(hint);
                }
                Err(e) => skipped.push(e.to_string()),
            }
        }
        notes = changed.iter().filter_map(|&id| p.note(id).and_then(|n| n.grace()).map(|g| g.main)).collect();
        Ok(())
    })?;
    if changed.is_empty() {
        edit.undo(project);
    }
    let mut message = if changed.is_empty() { format!("{label}: nothing to do") } else { format!("{} {done}", changed.len()) };
    if let Some(why) = skipped.first() {
        message.push_str(&format!(", {} skipped: {why}", skipped.len()));
    }
    if let Some(hint) = hints.first() {
        message.push_str(&format!(" ({hint})"));
    }
    changed.extend(notes);
    Ok(Applied { edit: (!changed.is_empty()).then_some(edit), message: Some(message), affected: changed, ..Applied::default() })
}

/// Linked notes become grace notes; grace notes become regular notes again.
fn to_grace(project: &mut Project, ids: Vec<u64>) -> Result<Applied, ActionError> {
    per_note(project, ids, "Convert grace note", "converted", |p, id| {
        if p.note(id).is_some_and(|n| n.grace().is_some()) {
            return p.grace_to_note(id).map(|()| None);
        }
        Ok(match p.note_to_grace(id)? {
            LinkChange::Kept => None,
            LinkChange::Legato => Some("link became legato"),
            LinkChange::Removed => Some("link removed"),
        })
    })
}

/// Runs a brush stroke operation as one edit; a refusal leaves the project alone and is reported.
fn stroke_edit(project: &mut Project, ids: &[u64], label: &str, run: fn(&mut Project, &[u64]) -> Result<bool, StrokeError>) -> Result<Applied, ActionError> {
    let mut refused = None;
    let edit = project.edit_notes(label, |p| {
        refused = run(p, ids).err();
        Ok(())
    })?;
    if let Some(e) = refused {
        edit.undo(project);
        return Ok(Applied { message: Some(format!("{label}: {e}")), ..Applied::default() });
    }
    Ok(edited(edit, ids.to_vec()))
}

fn flip_grace_timing(project: &mut Project, ids: Vec<u64>) -> Result<Applied, ActionError> {
    per_note(project, ids, "Flip grace timing", "flipped", |p, id| p.flip_grace_timing(id).map(|_| None))
}

fn skipped_message(skipped: usize) -> Option<String> {
    (skipped > 0).then(|| format!("{skipped} note(s) skipped"))
}

fn has_placement(p: &Project, n: &Note, t: Technique) -> bool {
    !harmonic_candidates(n.midi, t, &p.tuning, p.capo, TabOptions::default().max_fret).is_empty()
}

/// The harmonic state after `cur`: natural, pinch, none, skipping states the pitch has no placement for.
fn next_harmonic(p: &Project, n: &Note, cur: Option<Technique>) -> Option<Technique> {
    let has = |t| has_placement(p, n, t);
    let states = [None, Some(Technique::Harmonic), Some(Technique::PinchHarmonic)];
    let at = states.iter().position(|s| *s == cur).unwrap_or(0);
    (1..=states.len()).map(|step| states[(at + step) % states.len()]).find(|s| s.is_none_or(has)).flatten()
}

fn cycle_harmonic(project: &mut Project, ids: Vec<u64>) -> Result<Applied, ActionError> {
    let notes = eligible(project, &ids, Technique::Harmonic);
    let Some(first) = notes.first() else {
        return Ok(Applied { message: Some("Harmonic: no eligible note".to_owned()), ..Applied::default() });
    };
    let current = first.technique.filter(|t| matches!(t, Technique::Harmonic | Technique::PinchHarmonic));
    let target = next_harmonic(project, first, current);
    let fitting: Vec<Note> = notes.iter().filter(|n| target.is_none_or(|t| has_placement(project, n, t))).cloned().collect();
    let mut applied = set_technique(project, &fitting, target, "Harmonic", 0, true)?;
    applied.message = Some(
        match target {
            Some(Technique::Harmonic) => "Natural harmonic",
            Some(_) => "Pinch harmonic",
            None => "No harmonic",
        }
        .to_owned(),
    );
    Ok(applied)
}

/// Tap, slap, pop, none from the state of the first eligible note.
fn cycle_slap(project: &mut Project, ids: Vec<u64>) -> Result<Applied, ActionError> {
    let notes = eligible(project, &ids, Technique::Slap);
    let Some(first) = notes.first() else {
        return Ok(Applied { message: Some("Slap: no eligible note".to_owned()), ..Applied::default() });
    };
    let target = match first.technique {
        Some(Technique::Tap) => Some(Technique::Slap),
        Some(Technique::Slap) => Some(Technique::Pop),
        Some(Technique::Pop) => None,
        _ => Some(Technique::Tap),
    };
    let mut applied = set_technique(project, &notes, target, "Slap", 0, false)?;
    applied.message = Some(slap_name(target).to_owned());
    Ok(applied)
}

pub fn slap_name(t: Option<Technique>) -> &'static str {
    match t {
        Some(Technique::Tap) => "Tap",
        Some(Technique::Slap) => "Slap",
        Some(Technique::Pop) => "Pop",
        _ => "No slap",
    }
}

fn selected<'a>(notes: &'a [Note], set: &'a HashSet<u64>) -> impl Iterator<Item = &'a Note> {
    notes.iter().filter(|n| set.contains(&n.id))
}

fn selected_mut<'a>(notes: &'a mut [Note], set: &'a HashSet<u64>) -> impl Iterator<Item = &'a mut Note> {
    notes.iter_mut().filter(|n| set.contains(&n.id))
}

pub fn apply(project: &mut Project, sel: &Selection, action: NoteAction, grid: &SnapGrid) -> Result<Applied, ActionError> {
    let tempo = TempoMap::new(&project.measures);
    let order = time_order(&project.notes, &tempo);
    let mut selection = sel.clone();
    match action {
        NoteAction::SelectAll => {
            selection.select_all(&order);
            return Ok(Applied { selection: Some(selection), ..Applied::default() });
        }
        NoteAction::SelectNext { extend } | NoteAction::SelectPrevious { extend } => {
            selection.step(matches!(action, NoteAction::SelectNext { .. }), extend, &order);
            return Ok(Applied { selection: Some(selection), ..Applied::default() });
        }
        NoteAction::LinkHover if sel.ids.is_empty() => return Ok(Applied { link_hover: true, ..Applied::default() }),
        _ => {}
    }
    let ids: Vec<u64> = order.iter().copied().filter(|id| sel.contains(*id)).collect();
    let anchor = ids.first().copied().ok_or(ActionError::EmptySelection)?;
    let moved = with_graces(&project.notes, &ids);

    match action {
        NoteAction::SetStringFromTop(n) => {
            let string = project.tuning.open_strings.len().checked_sub(usize::from(n)).filter(|_| n > 0).and_then(|s| u8::try_from(s).ok());
            apply(project, sel, NoteAction::SetString(Some(string.ok_or(ActionError::NoPlacement)?)), grid)
        }
        NoteAction::OpenExactEdit => Ok(Applied { open_exact: sel.anchor.filter(|a| sel.contains(*a)).or(Some(anchor)), ..Applied::default() }),
        NoteAction::LinkHover => apply(project, sel, NoteAction::LinkSelection, grid),
        NoteAction::Delete { bridge } => {
            let edit = project.delete_notes(&ids, bridge);
            Ok(Applied { edit: Some(edit), selection: Some(Selection::default()), ..Applied::default() })
        }
        NoteAction::Duplicate => {
            let clip = Clipboard::copy(project, &tempo, &ids).ok_or(ActionError::EmptySelection)?;
            let (edit, new_ids) = clip.commit(project, &tempo, clip.end_pos(&tempo), "Duplicate")?;
            let mut chosen = Selection::default();
            chosen.set(new_ids.clone());
            Ok(Applied { edit: Some(edit), selection: Some(chosen), affected: new_ids, ..Applied::default() })
        }
        NoteAction::Transpose(by) => {
            let by = i32::from(by);
            let set: HashSet<u64> = moved.iter().copied().collect();
            let ok = selected(&project.notes, &set).all(|n| (0..=127).contains(&(i32::from(n.midi) + by)));
            if !ok {
                return Err(ActionError::OutOfRange);
            }
            let edit = project.edit_notes("Transpose", |p| {
                for n in selected_mut(&mut p.notes, &set) {
                    n.midi = (i32::from(n.midi) + by) as u8;
                }
                p.resolve_overlaps(&moved);
                Ok(())
            })?;
            Ok(edited(edit, moved))
        }
        NoteAction::Nudge { .. } | NoteAction::NudgeBeat(_) => {
            let first = project.note(anchor).map(|n| n.start).ok_or(ActionError::EmptySelection)?;
            let delta = match action {
                NoteAction::NudgeBeat(beats) => f64::from(beats),
                NoteAction::Nudge { steps } => {
                    let target = step_on_grid(&tempo, grid, first, steps);
                    tempo.pos_to_beats(target).zip(tempo.pos_to_beats(first)).map_or(0.0, |(t, f)| t - f)
                }
                _ => 0.0,
            };
            if delta == 0.0 {
                return Ok(Applied::default());
            }
            let view = EditCtx { project, tempo: &tempo, grid, px_per_sec: 1.0, threshold_px: 0.0, no_snap: true };
            let set: HashSet<u64> = moved.iter().copied().collect();
            let changes: Vec<_> = selected(&project.notes, &set).map(|n| shifted(&view, n, delta, 0)).collect();
            let edit = super::modify::apply_changes(project, &changes, "Nudge")?;
            Ok(edited(edit, moved))
        }
        NoteAction::Resize { steps } => {
            let min = min_subdivision_beats(grid);
            let beats = |p| tempo.pos_to_beats(p).unwrap_or(0.0);
            let set: HashSet<u64> = ids.iter().copied().collect();
            let new_ends: Vec<(u64, _)> = selected(&project.notes, &set)
                .map(|n| (n.id, step_on_grid(&tempo, grid, n.end, steps)))
                .filter(|&(id, end)| project.note(id).is_some_and(|n| beats(end) - beats(n.start) >= min - 1e-9))
                .collect();
            if new_ends.is_empty() {
                return Ok(Applied::default());
            }
            let edit = project.edit_notes("Resize", |p| {
                for (id, end) in &new_ends {
                    if let Some(n) = p.notes.iter_mut().find(|n| n.id == *id) {
                        n.end = *end;
                    }
                }
                p.resolve_overlaps(&ids);
                Ok(())
            })?;
            Ok(edited(edit, ids))
        }
        NoteAction::TogglePalmMute => toggle_technique(project, ids, Technique::PalmMute, "Palm mute", false),
        NoteAction::ToggleVibrato => toggle_flag(project, ids, "Vibrato", |n| n.technique == Some(Technique::Dead), |n| &mut n.vibrato),
        NoteAction::Bend => cycle_bend(project, &ids),
        NoteAction::ToggleGhost => toggle_flag(project, ids, "Ghost note", |_| false, |n| &mut n.ghost),
        NoteAction::ToGrace => to_grace(project, ids),
        NoteAction::FlipGraceTiming => flip_grace_timing(project, ids),
        // Down, up, none: from the first stroke among the notes.
        NoteAction::CycleBrush => stroke_edit(project, &ids, "Brush stroke", |p, ids| {
            let up = ids.iter().find_map(|&i| p.stroke_group(i)).and_then(|g| p.note(g[0])?.stroke()).is_some_and(|s| s.kind == GraceKind::StrokeUp);
            if !up {
                return p.stroke_selection(ids, None).map(|()| false);
            }
            let mains: std::collections::HashSet<u64> = ids.iter().filter_map(|&i| p.stroke_group(i)?.last().copied()).collect();
            mains.into_iter().try_for_each(|m| p.unstroke(m)).map(|()| false)
        }),
        NoteAction::FlipStrokeTiming => stroke_edit(project, &ids, "Flip stroke timing", |p, ids| {
            let mut mains: Vec<u64> = ids.iter().filter_map(|&i| p.stroke_group(i)?.last().copied()).collect();
            mains.dedup();
            mains.into_iter().try_for_each(|m| p.flip_stroke_timing(m).map(|_| ()))?;
            Ok(true)
        }),
        NoteAction::CycleHarmonic => cycle_harmonic(project, ids),
        NoteAction::CycleSlap => cycle_slap(project, ids),
        NoteAction::ToggleDead => toggle_technique(project, ids, Technique::Dead, "Dead note", true),
        NoteAction::LinkSelection => link_edit(project, ids, "Link notes", Project::link_selection),
        NoteAction::CycleSlide => cycle_slide(project, ids),
        NoteAction::ForceLegato => {
            let targets = link_targets(&ids);
            let sources: Vec<u64> = targets.iter().filter_map(|&id| project.incoming(id).filter(|l| l.1 == LinkType::Legato).map(|l| l.0)).collect();
            if sources.is_empty() || sources.len() < targets.len() {
                return link_edit(project, ids, "Force legato", Project::force_legato_selection);
            }
            let edit = project.edit_notes("Remove legato", |p| {
                sources.iter().for_each(|&s| {
                    p.unlink(s);
                });
                Ok(())
            })?;
            Ok(edited(edit, ids))
        }
        NoteAction::Grace => {
            let main = project.note(anchor).map_or(anchor, |n| n.grace().map_or(anchor, |g| g.main));
            Ok(Applied { grace_entry: Some(main), ..Applied::default() })
        }
        NoteAction::UnlinkSelection => {
            let with_link: Vec<u64> = ids.iter().copied().filter(|&id| project.outgoing(id).is_some() || project.pre_bend_of(id).is_some()).collect();
            if with_link.is_empty() {
                return Ok(Applied::default());
            }
            let edit = project.edit_notes("Unlink notes", |p| {
                with_link.iter().for_each(|&id| {
                    p.unlink(id);
                    p.remove_pre_bend(id);
                });
                Ok(())
            })?;
            Ok(edited(edit, with_link))
        }
        NoteAction::CycleLinkType => {
            let mut last = None;
            let mut changed = Vec::new();
            let edit = project.edit_notes("Change link type", |p| {
                for &id in &ids {
                    if let Some(kind) = p.cycle_link_type(id) {
                        last = Some(kind);
                        changed.push(id);
                    }
                }
                Ok(())
            })?;
            if changed.is_empty() {
                edit.undo(project);
                return Ok(Applied::default());
            }
            Ok(Applied { edit: Some(edit), message: last.map(|k| type_name(k).to_owned()), affected: changed, ..Applied::default() })
        }
        NoteAction::SetString(string) => {
            let (tuning, capo) = (project.tuning.clone(), project.capo);
            let fret_on = |s: u8, midi: u8| -> Option<u8> {
                let open = *tuning.open_strings.get(usize::from(s))?;
                let fret = midi.checked_sub(open)?;
                (capo..=MAX_FRET).contains(&fret).then_some(fret)
            };
            let set: HashSet<u64> = ids.iter().copied().collect();
            if let Some(s) = string {
                if selected(&project.notes, &set).any(|n| fret_on(s, n.midi).is_none()) {
                    return Err(ActionError::NoPlacement);
                }
            }
            let edit = project.edit_notes("Lock string", |p| {
                for n in selected_mut(&mut p.notes, &set) {
                    match string {
                        Some(s) => {
                            n.string_fret = fret_on(s, n.midi).map(|f| (s, f));
                            n.locked_fret = true;
                        }
                        None => {
                            n.string_fret = None;
                            n.locked_fret = false;
                        }
                    }
                }
                Ok(())
            })?;
            Ok(edited(edit, ids))
        }
        NoteAction::SelectAll
        | NoteAction::SelectNext { .. }
        | NoteAction::SelectPrevious { .. }
        | NoteAction::Copy
        | NoteAction::Cut
        | NoteAction::Paste
        | NoteAction::ToggleLetRing { .. }
        | NoteAction::EditMeasures => Ok(Applied::default()),
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/ui/note_editor/action.rs"]
mod tests;
