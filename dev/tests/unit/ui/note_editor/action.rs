use super::super::testkit::*;
use super::*;
use fretscribe_core::GraceKind;
use fretscribe_core::{Note, Technique};

fn sel(ids: &[u64]) -> Selection {
    let mut s = Selection::default();
    s.set(ids.to_vec());
    s
}

fn run(p: &mut Project, ids: &[u64], action: NoteAction) -> Result<Applied, ActionError> {
    apply(p, &sel(ids), action, &SnapGrid::new(&[4, 3]))
}

fn note(p: &Project, id: u64) -> &Note {
    p.note(id).unwrap()
}

#[test]
fn delete_with_and_without_bridge() {
    let mut p = project();
    let (a, b, c) = (add(&mut p, 60, 0.0, 1.0), add(&mut p, 62, 1.0, 2.0), add(&mut p, 64, 2.0, 3.0));
    p.link_notes(a, b, LinkType::Slide).unwrap();
    p.link_notes(b, c, LinkType::Slide).unwrap();
    let before = p.notes.clone();
    let applied = run(&mut p, &[b], NoteAction::Delete { bridge: true }).unwrap();
    assert_eq!(p.chain_of(a), [a, c]);
    assert_eq!(applied.selection, Some(Selection::default()));
    applied.edit.unwrap().undo(&mut p);
    assert_eq!(p.notes, before);
    run(&mut p, &[b], NoteAction::Delete { bridge: false }).unwrap();
    assert_eq!(p.chain_of(a), [a]);
}

#[test]
fn empty_selection_is_refused_for_edits_and_allowed_for_selection_commands() {
    let mut p = project();
    let a = add(&mut p, 60, 0.0, 1.0);
    assert_eq!(run(&mut p, &[], NoteAction::Transpose(1)).unwrap_err(), ActionError::EmptySelection);
    assert_eq!(run(&mut p, &[], NoteAction::SelectAll).unwrap().selection.unwrap().ids, [a]);
    assert!(run(&mut p, &[], NoteAction::LinkHover).unwrap().link_hover);
    let applied = run(&mut p, &[a], NoteAction::LinkHover).unwrap();
    assert!(!applied.link_hover);
    assert_eq!(applied.message.as_deref(), Some("0 linked"));
}

#[test]
fn transpose_moves_by_semitones_and_refuses_to_leave_the_range() {
    let mut p = project();
    let (a, b) = (add(&mut p, 60, 0.0, 1.0), add(&mut p, 127, 1.0, 2.0));
    run(&mut p, &[a], NoteAction::Transpose(-12)).unwrap();
    assert_eq!(note(&p, a).midi, 48);
    assert_eq!(run(&mut p, &[a, b], NoteAction::Transpose(1)).unwrap_err(), ActionError::OutOfRange);
    assert_eq!(note(&p, a).midi, 48);
}

#[test]
fn nudge_follows_the_grid_for_the_whole_selection() {
    let mut p = project();
    let (a, b) = (add(&mut p, 60, 1.0, 1.25), add(&mut p, 62, 2.0, 3.0));
    run(&mut p, &[a, b], NoteAction::Nudge { steps: 1 }).unwrap();
    assert_eq!((note(&p, a).start, note(&p, b).start), (at(1.25), at(2.25)));
    run(&mut p, &[a, b], NoteAction::Nudge { steps: 2 }).unwrap();
    assert_eq!(note(&p, a).start, at(1.5));
    run(&mut p, &[a, b], NoteAction::Nudge { steps: -1 }).unwrap();
    assert_eq!(note(&p, a).start, at(1.0 + 1.0 / 3.0));
}

#[test]
fn resize_steps_the_end_and_keeps_the_minimum() {
    let mut p = project();
    let a = add(&mut p, 60, 1.0, 1.25);
    run(&mut p, &[a], NoteAction::Resize { steps: 1 }).unwrap();
    assert_eq!(note(&p, a).end, at(1.0 + 1.0 / 3.0));
    let applied = run(&mut p, &[a], NoteAction::Resize { steps: -5 }).unwrap();
    assert!(applied.edit.is_none());
    assert_eq!(note(&p, a).end, at(1.0 + 1.0 / 3.0));
}

#[test]
fn duplicate_pastes_after_the_selection_and_selects_the_copy() {
    let mut p = project();
    let (a, b) = (add(&mut p, 60, 1.0, 2.0), add(&mut p, 62, 2.0, 3.0));
    p.link_notes(a, b, LinkType::Slide).unwrap();
    let applied = run(&mut p, &[a, b], NoteAction::Duplicate).unwrap();
    let ids = applied.selection.unwrap().ids;
    assert_eq!(ids.len(), 2);
    assert_eq!(note(&p, ids[0]).start, at(3.0));
    assert_eq!(p.outgoing(ids[0]), Some((ids[1], LinkType::Slide)));
}

#[test]
fn link_unlink_and_cycle_report_and_undo_in_one_step() {
    let mut p = project();
    let ids = [add(&mut p, 60, 0.0, 1.0), add(&mut p, 62, 1.0, 2.0), add(&mut p, 62, 2.0, 3.0), add(&mut p, 64, 3.0, 4.0)];
    let before = p.notes.clone();
    let applied = run(&mut p, &ids, NoteAction::LinkSelection).unwrap();
    assert_eq!(applied.message.as_deref(), Some("3 linked"));
    applied.edit.unwrap().undo(&mut p);
    assert_eq!(p.notes, before);
    let none = run(&mut p, &[ids[0]], NoteAction::LinkSelection).unwrap();
    assert!(none.edit.is_none());
    assert_eq!(none.message.as_deref(), Some("0 linked"));

    p.link_notes(ids[0], ids[1], LinkType::Slide).unwrap();
    let cycled = run(&mut p, &[ids[0]], NoteAction::CycleLinkType).unwrap();
    assert_eq!(cycled.message.as_deref(), Some("Shift slide"));
    assert_eq!(p.outgoing(ids[0]), Some((ids[1], LinkType::ShiftSlide)));
    assert!(run(&mut p, &[ids[3]], NoteAction::CycleLinkType).unwrap().edit.is_none());
    run(&mut p, &[ids[0], ids[3]], NoteAction::UnlinkSelection).unwrap();
    assert_eq!(p.outgoing(ids[0]), None);
    assert!(run(&mut p, &[ids[0]], NoteAction::UnlinkSelection).unwrap().edit.is_none());
}

#[test]
fn locking_a_string_sets_the_fret_and_unlocking_clears_it() {
    let mut p = project();
    let (a, low) = (add(&mut p, 64, 0.0, 1.0), add(&mut p, 40, 1.0, 2.0));
    run(&mut p, &[a], NoteAction::SetString(Some(4))).unwrap();
    assert_eq!((note(&p, a).string_fret, note(&p, a).locked_fret), (Some((4, 5)), true));
    assert_eq!(run(&mut p, &[a, low], NoteAction::SetString(Some(5))).unwrap_err(), ActionError::NoPlacement);
    run(&mut p, &[a], NoteAction::SetString(None)).unwrap();
    assert_eq!((note(&p, a).string_fret, note(&p, a).locked_fret), (None, false));
}

#[test]
fn stepping_selection_exact_edit_and_unavailable_actions() {
    let mut p = project();
    let (a, b) = (add(&mut p, 60, 0.0, 1.0), add(&mut p, 62, 1.0, 2.0));
    let next = run(&mut p, &[a], NoteAction::SelectNext { extend: true }).unwrap().selection.unwrap();
    assert_eq!(next.ids, [a, b]);
    assert_eq!(run(&mut p, &[b], NoteAction::OpenExactEdit).unwrap().open_exact, Some(b));
    assert_eq!(run(&mut p, &[a], NoteAction::Grace).unwrap().grace_entry, Some(a));
}

#[test]
fn force_legato_links_one_note_to_the_previous_and_reports_skips() {
    let mut p = project();
    let (a, b, c) = (add(&mut p, 60, 0.0, 0.5), add(&mut p, 62, 0.5, 1.0), add(&mut p, 62, 1.0, 1.5));
    let one = run(&mut p, &[b], NoteAction::ForceLegato).unwrap();
    assert_eq!((one.message.as_deref(), one.affected.clone()), (Some("1 linked"), vec![b]));
    assert_eq!(p.outgoing(a), Some((b, LinkType::Legato)));
    one.edit.unwrap().undo(&mut p);
    assert_eq!(p.outgoing(a), None);
    let none = run(&mut p, &[a], NoteAction::ForceLegato).unwrap();
    assert!(none.edit.is_none());
    assert_eq!(none.message.as_deref(), Some("0 linked, 1 skipped: there is no earlier note to link from"));
    let same = run(&mut p, &[c], NoteAction::ForceLegato).unwrap();
    assert_eq!(same.message.as_deref(), Some("0 linked, 1 skipped: both notes have the same pitch"));
    let all = run(&mut p, &[a, b], NoteAction::ForceLegato).unwrap();
    assert_eq!(all.message.as_deref(), Some("1 linked"));
}

#[test]
fn grace_on_a_grace_note_starts_an_entry_on_its_main_and_h_toggles_the_legato() {
    let mut p = project();
    let main = add(&mut p, 62, 1.0, 2.0);
    let grace = p.add_grace_note(main, None, GraceKind::Acciaccatura).unwrap();
    let applied = run(&mut p, &[grace], NoteAction::Grace).unwrap();
    assert_eq!((applied.grace_entry, applied.edit.is_some(), note(&p, grace).grace_of.unwrap().kind), (Some(main), false, GraceKind::Acciaccatura));
    assert_eq!(p.outgoing(grace), Some((main, LinkType::Legato)));
    let off = run(&mut p, &[main], NoteAction::ForceLegato).unwrap();
    assert_eq!(p.outgoing(grace), None, "H/P on a legato removes it");
    off.edit.unwrap().undo(&mut p);
    assert_eq!(p.outgoing(grace), Some((main, LinkType::Legato)));
    let moved = run(&mut p, &[grace], NoteAction::Transpose(1)).unwrap();
    assert_eq!(note(&p, grace).midi, 61);
    assert_eq!(moved.affected, [grace]);
    run(&mut p, &[grace], NoteAction::Delete { bridge: false }).unwrap();
    assert!(p.note(grace).is_none() && p.note(main).is_some());
}

#[test]
fn beat_nudge_moves_whole_beats() {
    let mut p = project();
    let a = add(&mut p, 60, 1.0, 2.0);
    let applied = run(&mut p, &[a], NoteAction::NudgeBeat(2)).unwrap();
    assert!(applied.edit.is_some());
    assert_eq!(p.note(a).unwrap().start, at(3.0));
    run(&mut p, &[a], NoteAction::NudgeBeat(-1)).unwrap();
    assert_eq!(p.note(a).unwrap().start, at(2.0));
}

#[test]
fn string_keys_count_from_the_highest_string() {
    let mut p = project();
    let a = add(&mut p, 64, 0.0, 1.0);
    let string = |p: &Project| p.note(a).unwrap().string_fret.map(|s| s.0);
    run(&mut p, &[a], NoteAction::SetStringFromTop(1)).unwrap();
    assert_eq!(string(&p), Some(5));
    run(&mut p, &[a], NoteAction::SetStringFromTop(2)).unwrap();
    assert_eq!(string(&p), Some(4));
    for n in [0, 7] {
        assert_eq!(run(&mut p, &[a], NoteAction::SetStringFromTop(n)).unwrap_err(), ActionError::NoPlacement);
    }
    p.tuning.open_strings = vec![28, 33, 38, 43];
    assert_eq!(run(&mut p, &[a], NoteAction::SetStringFromTop(5)).unwrap_err(), ActionError::NoPlacement);
}

#[test]
fn toggle_dead_sets_on_mixed_selections_then_clears_and_skips_ineligible() {
    let mut p = project();
    let (a, b, c) = (add(&mut p, 60, 0.0, 1.0), add(&mut p, 62, 1.0, 2.0), add(&mut p, 67, 2.0, 3.0));
    p.link_notes(a, b, LinkType::Bend).unwrap();
    p.notes.iter_mut().find(|n| n.id == c).unwrap().technique = Some(Technique::Dead);
    let before = p.notes.clone();
    let applied = run(&mut p, &[a, b, c], NoteAction::ToggleDead).unwrap();
    assert_eq!(applied.message.as_deref(), Some("2 note(s) skipped"));
    assert_eq!(note(&p, a).technique, Some(Technique::Bend));
    assert_eq!(note(&p, c).technique, None);
    assert_eq!(applied.affected, [c]);
    applied.edit.unwrap().undo(&mut p);
    assert_eq!(p.notes, before);
    run(&mut p, &[c], NoteAction::ToggleDead).unwrap();
    assert_eq!(note(&p, c).technique, None);
}

#[test]
fn toggle_dead_on_a_mix_sets_all_eligible_in_one_undo_step() {
    let mut p = project();
    let (a, b) = (add(&mut p, 60, 0.0, 1.0), add(&mut p, 62, 1.0, 2.0));
    p.notes[1].technique = Some(Technique::Dead);
    let edit = run(&mut p, &[a, b], NoteAction::ToggleDead).unwrap().edit.unwrap();
    assert!([a, b].iter().all(|&i| note(&p, i).technique == Some(Technique::Dead)));
    edit.undo(&mut p);
    assert_eq!((note(&p, a).technique, note(&p, b).technique), (None, Some(Technique::Dead)));
}

#[test]
fn cycle_harmonic_goes_natural_pinch_none_and_skips_states_without_placement() {
    let mut p = project();
    let (node, plain) = (add(&mut p, 52, 0.0, 1.0), add(&mut p, 53, 1.0, 2.0));
    let tech = |p: &Project, id| note(p, id).technique;
    let seen: Vec<_> = (0..3)
        .map(|_| {
            run(&mut p, &[node], NoteAction::CycleHarmonic).unwrap();
            tech(&p, node)
        })
        .collect();
    assert_eq!(seen, [Some(Technique::Harmonic), Some(Technique::PinchHarmonic), None]);
    let seen: Vec<_> = (0..2)
        .map(|_| {
            run(&mut p, &[plain], NoteAction::CycleHarmonic).unwrap();
            tech(&p, plain)
        })
        .collect();
    assert_eq!(seen, [Some(Technique::PinchHarmonic), None]);
}

#[test]
fn cycle_harmonic_follows_the_first_eligible_note_is_one_step_and_skips_linked_notes() {
    let mut p = project();
    let (a, b, c) = (add(&mut p, 52, 0.0, 1.0), add(&mut p, 52, 2.0, 3.0), add(&mut p, 60, 4.0, 5.0));
    p.notes[1].technique = Some(Technique::PinchHarmonic);
    let applied = run(&mut p, &[a, b], NoteAction::CycleHarmonic).unwrap();
    assert_eq!((note(&p, a).technique, note(&p, b).technique), (Some(Technique::Harmonic), Some(Technique::Harmonic)));
    applied.edit.unwrap().undo(&mut p);
    assert_eq!(note(&p, b).technique, Some(Technique::PinchHarmonic));
    p.link_notes(b, c, LinkType::Slide).unwrap_err();
    p.link_notes(a, c, LinkType::Slide).unwrap();
    let applied = run(&mut p, &[a, c], NoteAction::CycleHarmonic).unwrap();
    assert!(applied.edit.is_none());
}

#[test]
fn palm_mute_skips_notes_with_their_own_technique_and_only_dead_notes_refuse_vibrato() {
    let mut p = project();
    let (a, b, c, d) = (add(&mut p, 60, 0.0, 1.0), add(&mut p, 62, 1.0, 2.0), add(&mut p, 64, 3.0, 4.0), add(&mut p, 67, 5.0, 6.0));
    p.link_notes(a, b, LinkType::Bend).unwrap();
    p.notes[3].technique = Some(Technique::Dead);
    let all = [a, b, c, d];
    let applied = run(&mut p, &all, NoteAction::TogglePalmMute).unwrap();
    assert_eq!(all.map(|i| note(&p, i).technique), [Some(Technique::Bend), Some(Technique::PalmMute), Some(Technique::PalmMute), Some(Technique::Dead)]);
    assert_eq!((applied.message.as_deref(), applied.affected.is_empty()), (Some("2 note(s) skipped"), true));
    let applied = run(&mut p, &all, NoteAction::ToggleVibrato).unwrap();
    assert_eq!(all.map(|i| note(&p, i).vibrato), [true, true, true, false]);
    assert_eq!(applied.message.as_deref(), Some("1 note(s) skipped"));
    run(&mut p, &all, NoteAction::ToggleVibrato).unwrap();
    assert!(p.notes.iter().all(|n| !n.vibrato));
}

#[test]
fn linking_keeps_vibrato_and_a_dead_note_drops_it() {
    let mut p = project();
    let (a, b) = (add(&mut p, 60, 0.0, 1.0), add(&mut p, 62, 1.0, 2.0));
    run(&mut p, &[a], NoteAction::ToggleVibrato).unwrap();
    p.link_notes(a, b, LinkType::Slide).unwrap();
    assert_eq!((note(&p, a).technique, note(&p, a).vibrato), (Some(Technique::Slide), true));
    p.unlink(a);
    run(&mut p, &[a], NoteAction::ToggleDead).unwrap();
    assert!(!note(&p, a).vibrato);
}

#[test]
fn a_grace_note_or_its_main_note_can_be_dead_and_gets_its_link_back() {
    let mut p = project();
    let main = add(&mut p, 62, 2.0, 3.0);
    let grace = p.add_grace_note(main, Some(60), fretscribe_core::GraceKind::Acciaccatura).unwrap();
    let link = p.grace_link(grace);
    assert_ne!(link, LinkType::Dashed);
    for id in [grace, main] {
        run(&mut p, &[id], NoteAction::ToggleDead).unwrap();
        assert_eq!((note(&p, id).technique, p.grace_link(grace)), (Some(Technique::Dead), LinkType::Dashed));
        run(&mut p, &[id], NoteAction::ToggleDead).unwrap();
        assert_eq!((note(&p, id).technique, p.grace_link(grace)), (None, link));
    }
}

fn rhythm(p: &Project) -> Vec<(usize, i64, i64, bool)> {
    let layout = fretscribe_notation::staff::layout(&p.notes, &p.measures, &Default::default());
    let q = |x: f64| (x * 1e6).round() as i64;
    layout.events.iter().map(|e| (e.measure, q(e.beat_pos), q(e.duration_beats), e.rest)).collect()
}

fn played(p: &Project, id: u64) -> (f64, f64) {
    let n = fretscribe_core::perform::performance(p, false).into_iter().find(|n| n.id == id).unwrap();
    (n.start_sec, n.end_sec)
}

#[test]
fn to_grace_converts_the_linked_notes_in_one_undo_step_and_skips_the_others_with_a_hint() {
    let mut p = project();
    let (a, b, c, d) = (add(&mut p, 60, 0.0, 0.5), add(&mut p, 64, 0.5, 1.0), add(&mut p, 62, 2.0, 3.0), add(&mut p, 70, 4.0, 5.0));
    p.link_notes(a, b, LinkType::Slide).unwrap();
    let before = p.clone();
    let applied = run(&mut p, &[a, c, d], NoteAction::ToGrace).unwrap();
    assert_eq!(note(&p, a).grace_of.map(|g| (g.main, g.kind)), Some((b, GraceKind::Acciaccatura)));
    assert!(note(&p, c).grace_of.is_none() && note(&p, d).grace_of.is_none());
    assert_eq!(p.outgoing(a).map(|l| l.1), Some(LinkType::Slide));
    assert_eq!(applied.message.as_deref(), Some("1 converted, 2 skipped: it has no link to a main note"));
    assert!(applied.affected.contains(&a) && applied.affected.contains(&b));
    applied.edit.unwrap().undo(&mut p);
    assert_eq!(p, before);
    let nothing = run(&mut p, &[c], NoteAction::ToGrace).unwrap();
    assert!(nothing.edit.is_none() && nothing.affected.is_empty());
}

#[test]
fn a_tie_cannot_stay_a_link_from_a_grace_note_and_the_hint_says_so() {
    let mut p = project();
    let (a, b) = (add(&mut p, 60, 0.0, 0.5), add(&mut p, 60, 0.5, 1.0));
    p.link_notes(a, b, LinkType::Tied).unwrap();
    let applied = run(&mut p, &[a], NoteAction::ToGrace).unwrap();
    assert_eq!(applied.message.as_deref(), Some("1 converted (link removed)"));
    assert!(note(&p, a).grace_of.is_some() && note(&p, a).technique.is_none());
}

#[test]
fn flip_grace_timing_toggles_the_kind_and_the_main_start_in_one_undo_step() {
    let mut p = project();
    let (a, b) = (add(&mut p, 60, 0.5, 1.0), add(&mut p, 64, 1.0, 2.0));
    p.link_notes(a, b, LinkType::Slide).unwrap();
    run(&mut p, &[a], NoteAction::ToGrace).unwrap();
    let converted = p.clone();
    let applied = run(&mut p, &[a, b], NoteAction::FlipGraceTiming).unwrap();
    assert_eq!(note(&p, a).grace_of.map(|g| g.kind), Some(GraceKind::Appoggiatura));
    assert_eq!(note(&p, b).start, note(&p, a).start);
    assert_eq!(applied.message.as_deref(), Some("1 flipped, 1 skipped: note 2 is not a grace note"));
    applied.edit.unwrap().undo(&mut p);
    assert_eq!(p, converted);
    run(&mut p, &[a], NoteAction::FlipGraceTiming).unwrap();
    run(&mut p, &[a], NoteAction::FlipGraceTiming).unwrap();
    assert_eq!(p.notes, converted.notes, "flipping twice is a round trip");
}

#[test]
fn the_conversion_leaves_the_rhythm_of_the_staff_and_sounds_each_kind_right() {
    let mut p = project();
    add(&mut p, 55, 0.0, 1.0);
    let (a, b) = (add(&mut p, 60, 1.5, 2.0), add(&mut p, 64, 2.0, 3.0));
    add(&mut p, 57, 3.5, 4.0);
    p.link_notes(a, b, LinkType::Legato).unwrap();
    let mut reference = p.clone();
    reference.notes.retain(|n| n.id != a);
    run(&mut p, &[a], NoteAction::ToGrace).unwrap();
    assert_eq!(rhythm(&p), rhythm(&reference), "a grace note takes no rhythmic time");

    let tempo = fretscribe_core::TempoMap::new(&p.measures);
    let sec = |pos| tempo.pos_to_sec(pos);
    let (g_start, g_end, m_start) = (sec(note(&p, a).start), sec(note(&p, a).end), sec(note(&p, b).start));
    assert!((played(&p, b).0 - m_start).abs() < 1e-6, "an acciaccatura leaves its main note on its start");
    run(&mut p, &[a], NoteAction::FlipGraceTiming).unwrap();
    assert!((played(&p, b).0 - g_end).abs() < 1e-6, "an appoggiatura delays the main note until it ends");
    let grace = played(&p, a);
    assert!((grace.0 - g_start).abs() < 1e-6 && (grace.1 - g_end).abs() < 1e-6, "and sounds where it is written");
}

#[test]
fn ctrl_g_on_a_grace_note_turns_it_back_into_a_note_in_one_undo_step() {
    let mut p = project();
    let (a, b) = (add(&mut p, 60, 0.5, 1.0), add(&mut p, 64, 1.0, 2.0));
    p.link_notes(a, b, LinkType::Slide).unwrap();
    let plain = p.clone();
    run(&mut p, &[a], NoteAction::ToGrace).unwrap();
    let grace = p.clone();
    let applied = run(&mut p, &[a], NoteAction::ToGrace).unwrap();
    assert_eq!(p.notes, plain.notes);
    applied.edit.unwrap().undo(&mut p);
    assert_eq!(p, grace);
}

#[test]
fn brush_strokes_cycle_flip_and_unlink() {
    let mut p = project();
    let ids = [add(&mut p, 40, 1.0, 2.0), add(&mut p, 45, 1.0, 2.0), add(&mut p, 50, 1.0, 2.0)];
    let plain = p.notes.clone();
    run(&mut p, &ids, NoteAction::CycleBrush).unwrap();
    assert_eq!(note(&p, ids[0]).stroke().map(|g| g.kind), Some(GraceKind::StrokeDown));
    run(&mut p, &ids, NoteAction::CycleBrush).unwrap();
    assert_eq!(note(&p, ids[2]).stroke().map(|g| g.kind), Some(GraceKind::StrokeUp));
    run(&mut p, &ids, NoteAction::FlipStrokeTiming).unwrap();
    assert!(!note(&p, ids[2]).stroke().unwrap().on_beat);
    assert!(run(&mut p, &ids, NoteAction::UnlinkSelection).unwrap().edit.is_none(), "unlink leaves strokes alone");
    // Third press: the stroke goes away.
    run(&mut p, &ids, NoteAction::CycleBrush).unwrap();
    assert_eq!(p.notes, plain);
    let one = run(&mut p, &ids[..1], NoteAction::CycleBrush).unwrap();
    assert!(one.edit.is_none() || p.stroke_group(ids[0]).is_some());
}

#[test]
fn an_ineligible_selection_is_skipped_with_a_message() {
    let mut p = project();
    let (a, b) = (add(&mut p, 40, 1.0, 2.0), add(&mut p, 45, 1.5, 2.0));
    let applied = run(&mut p, &[a, b], NoteAction::CycleBrush).unwrap();
    assert!(applied.edit.is_none() && applied.message.is_some());
    assert!(note(&p, a).grace_of.is_none());
}

#[test]
fn toggle_ghost_sets_on_mixed_selections_in_one_undo_step_and_coexists_with_other_techniques() {
    let mut p = project();
    let (a, b, c) = (add(&mut p, 60, 0.0, 1.0), add(&mut p, 62, 1.0, 2.0), add(&mut p, 64, 2.0, 3.0));
    p.notes[1].ghost = true;
    p.notes[2].technique = Some(Technique::Dead);
    run(&mut p, &[a], NoteAction::TogglePalmMute).unwrap();
    let before = p.notes.clone();
    let applied = run(&mut p, &[a, b, c], NoteAction::ToggleGhost).unwrap();
    assert!([a, b, c].iter().all(|&i| note(&p, i).ghost), "dead notes are eligible too");
    assert_eq!((note(&p, a).technique, note(&p, c).technique), (Some(Technique::PalmMute), Some(Technique::Dead)));
    assert!(applied.message.is_none());
    applied.edit.unwrap().undo(&mut p);
    assert_eq!(p.notes, before);
    run(&mut p, &[a, b, c], NoteAction::ToggleGhost).unwrap();
    run(&mut p, &[a, b, c], NoteAction::ToggleGhost).unwrap();
    assert!(p.notes.iter().all(|n| !n.ghost));
    assert_eq!(note(&p, a).technique, Some(Technique::PalmMute));
}

#[test]
fn bend_cycles_link_pre_bend_off_on_two_notes_and_draws_from_one() {
    let mut p = project();
    let (a, b) = (add(&mut p, 62, 0.0, 1.0), add(&mut p, 64, 1.0, 2.0));
    let state = |p: &Project| (p.outgoing(a).map(|l| l.1), p.pre_bend_of(a).is_some());
    assert_eq!(run(&mut p, &[a], NoteAction::Bend).unwrap().bend_draw, Some(a), "one plain note: the editor draws");
    let seq: Vec<_> = (0..4)
        .map(|_| {
            let edit = run(&mut p, &[a, b], NoteAction::Bend).unwrap().edit.unwrap();
            let s = state(&p);
            edit.undo(&mut p);
            run(&mut p, &[a, b], NoteAction::Bend).unwrap();
            s
        })
        .collect();
    assert_eq!(seq[0], (Some(LinkType::Bend), false));
    run(&mut p, &[a, b], NoteAction::Bend).unwrap();
    assert_eq!(state(&p), (Some(LinkType::Bend), true), "link, then link + pre-bend");
    run(&mut p, &[a, b], NoteAction::Bend).unwrap();
    assert_eq!(state(&p), (None, false), "then off");
    assert_eq!(p.notes.len(), 2);
}

#[test]
fn bend_on_one_note_with_a_pre_bend_or_link_steps_to_the_next_state_and_unlink_clears_the_pre_bend() {
    let mut p = project();
    let (a, b) = (add(&mut p, 62, 0.0, 1.0), add(&mut p, 64, 1.0, 2.0));
    p.link_notes(a, b, LinkType::Bend).unwrap();
    run(&mut p, &[a], NoteAction::Bend).unwrap();
    assert!(p.pre_bend_of(a).is_some() && p.outgoing(a).is_some());
    let edit = run(&mut p, &[a], NoteAction::UnlinkSelection).unwrap().edit.unwrap();
    assert!(p.pre_bend_of(a).is_none() && p.outgoing(a).is_none(), "unlink removes the pre-bend too");
    edit.undo(&mut p);
    assert!(p.pre_bend_of(a).is_some() && p.outgoing(a).is_some(), "one undo step");
    run(&mut p, &[a], NoteAction::Bend).unwrap();
    assert!(p.pre_bend_of(a).is_none() && p.outgoing(a).is_none());
    run(&mut p, &[a], NoteAction::Bend).unwrap();
    let c = add(&mut p, 67, 4.0, 5.0);
    run(&mut p, &[c], NoteAction::Bend).unwrap();
    run(&mut p, &[a, c, b], NoteAction::Bend).unwrap();
    assert_eq!(p.notes.iter().filter(|n| n.grace_of.is_some()).count(), 0, "three notes: nothing");
}

#[test]
fn dead_and_harmonic_notes_take_no_pre_bend_and_a_pre_bend_note_takes_no_dead() {
    let mut p = project();
    let (a, d) = (add(&mut p, 62, 0.0, 1.0), add(&mut p, 64, 1.0, 2.0));
    p.notes[1].technique = Some(Technique::Dead);
    p.add_pre_bend(a, None).unwrap();
    let applied = run(&mut p, &[a], NoteAction::ToggleDead).unwrap();
    assert!(applied.edit.is_none() && note(&p, a).technique.is_none());
    assert!(!p.can_pre_bend(d));
}

#[test]
fn cycle_slide_goes_legato_then_shift_then_none_in_one_undo_step_each() {
    let mut p = project();
    let ids = [add(&mut p, 60, 0.0, 1.0), add(&mut p, 65, 1.0, 2.0), add(&mut p, 70, 2.0, 3.0)];
    let before = p.notes.clone();
    for (kind, name) in [(Some(LinkType::Slide), "2 linked"), (Some(LinkType::ShiftSlide), "Shift slide"), (None, "No slide")] {
        let applied = run(&mut p, &ids, NoteAction::CycleSlide).unwrap();
        assert_eq!(applied.message.as_deref(), Some(name));
        assert_eq!((p.outgoing(ids[0]).map(|l| l.1), p.outgoing(ids[1]).map(|l| l.1)), (kind, kind));
        if kind.is_none() {
            applied.edit.unwrap().undo(&mut p);
            assert_eq!(p.outgoing(ids[1]).map(|l| l.1), Some(LinkType::ShiftSlide));
        }
    }
    assert_ne!(p.notes, before);
    // One note: slides in from the note before it.
    let mut p = project();
    let (a, b) = (add(&mut p, 60, 0.0, 1.0), add(&mut p, 65, 1.0, 2.0));
    run(&mut p, &[b], NoteAction::CycleSlide).unwrap();
    assert_eq!(p.outgoing(a), Some((b, LinkType::Slide)));
}

#[test]
fn cycle_slap_goes_tap_slap_pop_none_from_the_first_note_and_leaves_other_techniques() {
    let mut p = project();
    let (a, b, c) = (add(&mut p, 40, 0.0, 1.0), add(&mut p, 43, 1.0, 2.0), add(&mut p, 45, 2.0, 3.0));
    p.notes[1].technique = Some(Technique::PalmMute);
    p.notes[2].technique = Some(Technique::Pop);
    let ids = [a, b, c];
    for (want, message) in [(Some(Technique::Tap), "Tap"), (Some(Technique::Slap), "Slap"), (Some(Technique::Pop), "Pop"), (None, "No slap")] {
        let applied = run(&mut p, &ids, NoteAction::CycleSlap).unwrap();
        assert_eq!(applied.message.as_deref(), Some(message));
        assert_eq!((note(&p, a).technique, note(&p, b).technique, note(&p, c).technique), (want, Some(Technique::PalmMute), want), "{message}");
    }
    let applied = run(&mut p, &ids, NoteAction::CycleSlap).unwrap();
    applied.edit.unwrap().undo(&mut p);
    assert_eq!(note(&p, a).technique, None);
    // A link source keeps its link technique, and harmonics are exclusive.
    p.link_notes(a, c, LinkType::Slide).unwrap();
    p.notes[0].technique = Some(Technique::Slide);
    run(&mut p, &[a], NoteAction::CycleSlap).unwrap();
    assert_eq!(note(&p, a).technique, Some(Technique::Slide));
}

#[test]
fn brush_cycles_down_up_none_and_unlink_keeps_the_stroke() {
    let mut p = project();
    let ids = [add(&mut p, 40, 0.0, 1.0), add(&mut p, 45, 0.0, 1.0), add(&mut p, 50, 0.0, 1.0)];
    let next = add(&mut p, 52, 1.0, 2.0);
    let kind = |p: &Project| p.notes.iter().find_map(|n| n.stroke()).map(|s| s.kind);
    let steps = [Some(GraceKind::StrokeDown), Some(GraceKind::StrokeUp), None];
    for want in steps {
        run(&mut p, &ids, NoteAction::CycleBrush).unwrap();
        assert_eq!(kind(&p), want);
    }
    run(&mut p, &ids, NoteAction::CycleBrush).unwrap();
    // Linking and unlinking a stroked note neither clears nor needs the stroke.
    p.link_notes(ids[2], next, LinkType::Slide).unwrap();
    run(&mut p, &[ids[2]], NoteAction::UnlinkSelection).unwrap();
    assert_eq!((kind(&p), p.outgoing(ids[2])), (Some(GraceKind::StrokeDown), None));
    p.link_notes(ids[2], next, LinkType::Slide).unwrap();
    run(&mut p, &ids, NoteAction::CycleBrush).unwrap();
    run(&mut p, &ids, NoteAction::CycleBrush).unwrap();
    assert_eq!((kind(&p), p.outgoing(ids[2]).is_some()), (None, true), "the off step keeps the link");
}

#[test]
fn dead_toggles_on_either_end_of_a_slide_but_not_both() {
    let mut p = project();
    let (a, b) = (add(&mut p, 60, 0.0, 1.0), add(&mut p, 67, 1.0, 2.0));
    p.link_notes(a, b, LinkType::Slide).unwrap();
    run(&mut p, &[a], NoteAction::ToggleDead).unwrap();
    assert_eq!(note(&p, a).technique, Some(Technique::Dead));
    assert_eq!(p.outgoing(a).map(|l| l.0), Some(b));
    assert_eq!(run(&mut p, &[b], NoteAction::ToggleDead).unwrap().message.as_deref(), Some("Dead note: no eligible note"));
    run(&mut p, &[a], NoteAction::ToggleDead).unwrap();
    run(&mut p, &[b], NoteAction::ToggleDead).unwrap();
    assert_eq!(note(&p, b).technique, Some(Technique::Dead));
}
