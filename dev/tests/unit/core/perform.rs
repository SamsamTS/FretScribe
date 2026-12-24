use super::*;
use crate::model::{GraceKind, GraceNote, Legato, LegatoLink, TimePos};
use crate::testkit::{add, project};

const T: PerformTuning = PerformTuning::DEFAULT;
/// Seconds per beat of the test project (120 bpm).
const B: f64 = 0.5;

fn note(p: &mut Project, id: u64) -> &mut Note {
    p.notes.iter_mut().find(|n| n.id == id).unwrap()
}

fn link(p: &mut Project, from: u64, to: u64, technique: Technique) {
    let n = note(p, from);
    (n.link_to, n.technique) = (Some(to), Some(technique));
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} != {b}");
}

/// A chain of notes given as `(midi, start beat, end beat)`, joined by `links`.
fn chain(notes: &[(u8, f64, f64)], links: &[Technique]) -> PlayedNote {
    let mut p = project(8.0);
    let ids: Vec<u64> = notes.iter().map(|&(m, s, e)| add(&mut p, m, s, e)).collect();
    for (pair, &technique) in ids.windows(2).zip(links) {
        link(&mut p, pair[0], pair[1], technique);
    }
    let mut played = performance(&p, false);
    assert_eq!(played.len(), 1);
    played.remove(0)
}

fn at(n: &PlayedNote, beat: f64) -> f32 {
    value_at(&n.pitch_curve, beat * B)
}

#[test]
fn a_slide_is_one_linear_event_gliding_just_before_the_destination() {
    let n = chain(&[(60, 0.0, 1.0), (65, 1.0, 2.0)], &[Technique::Slide]);
    close(n.start_sec, 0.0);
    close(n.end_sec, 2.0 * B);
    assert_eq!(n.midi, 60);
    assert_eq!(n.pitch_curve, vec![(B - T.min_ramp_sec, 0.0), (B, 5.0)]);
    close(f64::from(value_at(&n.pitch_curve, B - T.min_ramp_sec / 2.0)), 2.5);
}

#[test]
fn windows_follow_the_gap_and_stay_inside_the_source() {
    let gap = chain(&[(60, 0.0, 1.0), (62, 1.5, 2.0)], &[Technique::Slide]);
    assert_eq!(gap.pitch_curve, vec![(B, 0.0), (1.5 * B, 2.0)]);
    let long = chain(&[(60, 0.0, 1.0), (62, 4.0, 5.0)], &[Technique::Slide]);
    close(long.pitch_curve[0].0, 4.0 * B - T.max_ramp_sec);
    let tiny = chain(&[(60, 1.0, 1.0625), (62, 1.0625, 2.0)], &[Technique::Slide]);
    close(tiny.pitch_curve[0].0, B);
}

#[test]
fn bends_are_smooth_and_chains_continue_the_curve() {
    let bend = chain(&[(60, 0.0, 1.0), (62, 1.0, 2.0)], &[Technique::Bend]);
    assert!(bend.pitch_curve.len() > 5);
    assert!(bend.pitch_curve.windows(2).all(|w| w[1].1 >= w[0].1 && w[1].0 - w[0].0 <= T.curve_step_sec + 1e-9));
    assert!(bend.pitch_curve[1].1 < 0.2, "eased in");
    close(f64::from(at(&bend, 2.0)), 2.0);

    let release = chain(&[(62, 0.0, 1.0), (60, 1.0, 2.0)], &[Technique::Bend]);
    close(f64::from(at(&release, 0.0)), 0.0);
    close(f64::from(at(&release, 1.0)), -2.0);

    let notes = [(60, 0.0, 1.0), (62, 1.0, 2.0), (60, 2.0, 3.0)];
    let up_down = chain(&notes, &[Technique::Bend, Technique::Bend]);
    close(up_down.end_sec, 3.0 * B);
    close(f64::from(at(&up_down, 1.5)), 2.0);
    close(f64::from(at(&up_down, 3.0)), 0.0);

    let slide_bend = chain(&[(60, 0.0, 1.0), (64, 1.0, 2.0), (66, 2.0, 3.0)], &[Technique::Slide, Technique::Bend]);
    close(f64::from(at(&slide_bend, 1.5)), 4.0);
    close(f64::from(at(&slide_bend, 3.0)), 6.0);

    // Pre-bend: the first note is the bent pitch, released into the second.
    let pre = chain(&[(62, 0.0, 0.0625), (60, 0.0625, 2.0)], &[Technique::Bend]);
    close(f64::from(at(&pre, 2.0)), -2.0);
    close(pre.pitch_curve[0].0, 0.0);
}

#[test]
fn ties_join_without_a_curve_also_inside_a_chain() {
    let tie = chain(&[(60, 0.0, 1.0), (60, 1.0, 2.0)], &[Technique::Tie]);
    close(tie.end_sec, 2.0 * B);
    assert!(tie.pitch_curve.is_empty());
    let n = chain(&[(60, 0.0, 1.0), (60, 1.0, 2.0), (63, 2.0, 3.0)], &[Technique::Tie, Technique::Slide]);
    close(f64::from(at(&n, 1.5)), 0.0);
    close(f64::from(at(&n, 3.0)), 3.0);
}

#[test]
fn legato_is_a_soft_new_event_that_cuts_its_source() {
    let mut p = project(8.0);
    let (a, b, c) = (add(&mut p, 60, 0.0, 1.0), add(&mut p, 62, 1.0, 2.0), add(&mut p, 64, 2.5, 3.0));
    link(&mut p, a, b, Technique::Slide);
    note(&mut p, c).legato = Some(LegatoLink { kind: Legato::HammerOn, from: b });
    let played = performance(&p, false);
    assert_eq!(played.len(), 2);
    close(played[0].end_sec, 2.5 * B);
    assert_eq!((played[1].attack, played[1].velocity), (Attack::Hammer, T.soft_velocity));
    assert_eq!((played[0].attack, played[0].velocity), (Attack::Pick, T.velocity));
}

#[test]
fn an_acciaccatura_ends_where_its_main_starts_and_an_appoggiatura_sounds_on_the_beat_before_it() {
    for kind in [GraceKind::Acciaccatura, GraceKind::Appoggiatura] {
        let mut p = project(8.0);
        let main = add(&mut p, 64, 2.0, 3.0);
        let (s, e) = if kind == GraceKind::Acciaccatura { (1.875, 2.0) } else { (2.0, 2.25) };
        let grace = add(&mut p, 62, s, e);
        note(&mut p, grace).grace_of = Some(GraceNote { main, kind, on_beat: false });
        note(&mut p, main).legato = Some(LegatoLink { kind: Legato::HammerOn, from: grace });
        let played = performance(&p, false);
        let g = played.iter().find(|n| n.id == grace).unwrap();
        let m = played.iter().find(|n| n.id == main).unwrap();
        close(m.start_sec, e * B);
        close(g.start_sec, s * B);
        close(g.end_sec, e * B);
        close(m.end_sec, 3.0 * B);
        assert_eq!((g.velocity, m.attack), (T.grace_velocity, Attack::Hammer));
    }
}

#[test]
fn articulations_set_kind_velocity_and_length() {
    let mut p = project(8.0);
    let kinds =
        [(Technique::Dead, Articulation::Dead), (Technique::PalmMute, Articulation::Muted), (Technique::Harmonic, Articulation::Harmonic), (Technique::PinchHarmonic, Articulation::PinchHarmonic)];
    for (i, (technique, _)) in kinds.iter().enumerate() {
        let id = add(&mut p, 60, i as f64, i as f64 + 1.0);
        note(&mut p, id).technique = Some(*technique);
    }
    let played = performance(&p, false);
    assert_eq!(played.iter().map(|n| n.kind).collect::<Vec<_>>(), kinds.map(|k| k.1));
    close(played[0].end_sec - played[0].start_sec, T.dead_sec);
    assert_eq!(played[0].velocity, T.dead_velocity);
    close(played[1].end_sec - played[1].start_sec, T.palm_mute_max_sec);
    close(played[2].end_sec, 3.0 * B);
}

#[test]
fn vibrato_waits_then_oscillates_over_its_own_note() {
    let mut p = project(8.0);
    let id = add(&mut p, 60, 0.0, 2.0);
    note(&mut p, id).vibrato = true;
    let curve = performance(&p, false).remove(0).pitch_curve;
    close(curve[0].0, T.vibrato_delay_sec);
    let depth = (T.vibrato_cents / 100.0) as f32;
    let peak = curve.iter().map(|c| c.1.abs()).fold(0.0, f32::max);
    assert!(peak <= depth + 1e-6 && peak > depth * 0.9);
    close(f64::from(value_at(&curve, 0.05)), 0.0);
    close(f64::from(value_at(&curve, 1.0)), 0.0);

    let mut p = project(8.0);
    let (a, b) = (add(&mut p, 60, 0.0, 1.0), add(&mut p, 62, 1.0, 4.0));
    link(&mut p, a, b, Technique::Bend);
    note(&mut p, b).vibrato = true;
    let curve = performance(&p, false).remove(0).pitch_curve;
    let around = |from: f64, to: f64| curve.iter().filter(move |c| c.0 > from && c.0 < to).map(|c| c.1);
    assert!(around(0.0, B - 1e-6).all(|v| (0.0..=2.0).contains(&v)), "none on the source");
    let held = around(B + T.vibrato_delay_sec, 4.0 * B);
    let (lo, hi) = held.fold((f32::MAX, f32::MIN), |m, v| (m.0.min(v), m.1.max(v)));
    assert!(lo < 2.0 - depth * 0.9 && hi > 2.0 + depth * 0.9);
}

#[test]
fn let_ring_extends_only_where_ring_ends_says() {
    let mut p = project(8.0);
    let (a, b) = (add(&mut p, 60, 0.0, 1.0), add(&mut p, 64, 4.0, 5.0));
    for id in [a, b] {
        note(&mut p, id).string_fret = Some((1, 3));
    }
    p.set_let_ring(0, true, false).unwrap();
    let played = performance(&p, false);
    close(played[0].end_sec, 4.0 * B);
    close(played[1].end_sec, 5.0 * B);
    note(&mut p, a).technique = Some(Technique::PalmMute);
    assert!(performance(&p, false)[0].end_sec < B);
    // A legato from a palm-muted note does not lengthen it.
    note(&mut p, b).legato = Some(LegatoLink { kind: Legato::HammerOn, from: a });
    assert!(performance(&p, false)[0].end_sec < B);
}

#[test]
fn a_chord_stays_separate_and_an_empty_project_is_silent() {
    let mut p = project(8.0);
    assert!(performance(&p, false).is_empty());
    for midi in [60, 64, 67] {
        add(&mut p, midi, 1.0, 2.0);
    }
    let played = performance(&p, false);
    assert_eq!(played.iter().map(|n| n.midi).collect::<Vec<_>>(), [60, 64, 67]);
    assert!(played.iter().all(|n| n.start_sec == B && n.end_sec == 2.0 * B));
    assert_eq!(p.notes[0].start, TimePos::at(1, 1.0));
}

#[test]
fn auto_vibrato_swells_then_fades_over_a_held_single_note() {
    let mut p = project(8.0);
    add(&mut p, 60, 0.0, 4.0);
    let curve = performance(&p, true).remove(0).pitch_curve;
    let (len, depth) = (4.0 * B, (T.vibrato_cents / 100.0) as f32);
    let widest = |from: f64, to: f64| curve.iter().filter(|c| c.0 >= from * len && c.0 < to * len).map(|c| c.1.abs()).fold(0.0, f32::max);
    assert!(widest(0.28, 0.38) > 0.85 * depth);
    assert!(widest(0.0, 0.08) < 0.3 * depth && widest(0.92, 1.0) < 0.2 * depth);
    assert!(widest(0.55, 0.75) < widest(0.33, 0.5));
    assert!(curve.iter().all(|c| c.1.abs() <= depth));
    assert_eq!((curve[0].1, curve[curve.len() - 1].1), (0.0, 0.0));
    assert!(performance(&p, false)[0].pitch_curve.is_empty());
}

/// Which of the played notes got a pitch curve with auto vibrato on.
fn swells(p: &Project) -> Vec<bool> {
    performance(p, true).iter().map(|n| !n.pitch_curve.is_empty()).collect()
}

#[test]
fn auto_vibrato_needs_a_long_enough_plain_single_note() {
    let mut p = project(8.0);
    add(&mut p, 60, 0.0, 1.0);
    add(&mut p, 60, 1.0, 1.9375);
    add(&mut p, 60, 2.0, 3.0);
    add(&mut p, 64, 2.0, 3.0);
    assert_eq!(swells(&p), [true, false, false, false]);

    let mut p = project(8.0);
    for (i, technique) in [Technique::Dead, Technique::PalmMute].into_iter().enumerate() {
        let id = add(&mut p, 60, i as f64, i as f64 + 1.0);
        note(&mut p, id).technique = Some(technique);
    }
    let main = add(&mut p, 64, 3.0, 4.0);
    let grace = add(&mut p, 62, 2.5, 3.0);
    note(&mut p, grace).grace_of = Some(GraceNote { main, kind: GraceKind::Acciaccatura, on_beat: false });
    assert_eq!(swells(&p), [false, false, false, true]);

    // A tie is one held note, too short here without its second half; a slide is not.
    let mut p = project(8.0);
    let (a, b) = (add(&mut p, 60, 0.0, 0.5), add(&mut p, 60, 0.5, 1.0));
    link(&mut p, a, b, Technique::Tie);
    assert_eq!(swells(&p), [true]);
    let (c, d) = (add(&mut p, 62, 2.0, 3.0), add(&mut p, 65, 3.0, 4.0));
    link(&mut p, c, d, Technique::Slide);
    let slide = performance(&p, true).remove(1).pitch_curve;
    assert_eq!(slide, performance(&p, false)[1].pitch_curve);
}

#[test]
fn no_auto_vibrato_when_let_ring_makes_notes_overlap() {
    let mut p = project(8.0);
    let (a, b) = (add(&mut p, 60, 0.0, 1.0), add(&mut p, 64, 2.0, 3.0));
    // After the barline, where the ringing stops.
    add(&mut p, 67, 4.0, 5.0);
    for (id, string) in [(a, 1), (b, 2)] {
        note(&mut p, id).string_fret = Some((string, 3));
    }
    assert_eq!(swells(&p), [true, true, true]);
    p.set_let_ring(0, true, false).unwrap();
    assert_eq!(swells(&p), [false, false, true]);
    // Ringing alone is fine.
    p.notes.retain(|n| n.id != b);
    assert_eq!(swells(&p), [true, true]);
}

#[test]
fn a_slide_from_a_grace_note_happens_where_it_ends_on_or_before_the_beat() {
    for kind in [GraceKind::Acciaccatura, GraceKind::Appoggiatura] {
        let mut p = project(8.0);
        let main = add(&mut p, 64, 2.0, 3.0);
        let (s, e) = if kind == GraceKind::Acciaccatura { (1.875, 2.0) } else { (2.0, 2.25) };
        let grace = add(&mut p, 60, s, e);
        note(&mut p, grace).grace_of = Some(GraceNote { main, kind, on_beat: false });
        link(&mut p, grace, main, Technique::Slide);
        let played = performance(&p, false);
        let ev = played.iter().find(|n| n.id == grace).unwrap();
        assert!(played.iter().all(|n| n.id != main), "one slid note");
        close(ev.start_sec, s * B);
        close(ev.end_sec, 3.0 * B);
        let (_, last) = *ev.pitch_curve.last().unwrap();
        assert_eq!(last, 4.0, "{kind:?} ends on the main pitch");
        let first_moved = ev.pitch_curve.iter().find(|p| p.1 > 0.0).unwrap().0;
        assert!(first_moved >= e * B - 1e-6, "{kind:?}: the slide starts after the grace note: {first_moved}");
        assert!(ev.pitch_curve.iter().filter(|p| p.1 == 0.0).all(|p| p.0 <= e * B + 1e-6));
    }
}

#[test]
fn ghost_notes_play_softer_but_not_silent() {
    let mut p = project(8.0);
    let (a, b) = (add(&mut p, 60, 0.0, 1.0), add(&mut p, 62, 1.0, 2.0));
    note(&mut p, b).ghost = true;
    let v: Vec<u8> = performance(&p, false).iter().map(|n| n.velocity).collect();
    assert_eq!(v, [T.velocity, (u32::from(T.velocity) * u32::from(T.ghost_percent) / 100) as u8]);
    note(&mut p, a).technique = Some(Technique::Dead);
    note(&mut p, a).ghost = true;
    assert!(performance(&p, false)[0].velocity <= (u32::from(T.dead_velocity) * u32::from(T.ghost_percent) / 100) as u8);
}

#[test]
fn a_pre_bend_never_sounds_and_does_not_delay_its_main_note() {
    let mut p = project(8.0);
    let main = add(&mut p, 62, 0.0, 2.0);
    let before = performance(&p, false);
    p.add_pre_bend(main, None).unwrap();
    let after = performance(&p, false);
    assert_eq!(after.len(), 1);
    assert_eq!((after[0].midi, after[0].start_sec, after[0].velocity), (before[0].midi, before[0].start_sec, before[0].velocity));
}

#[test]
fn a_shift_slide_picks_the_destination_again() {
    let mut p = project(8.0);
    let ids = [add(&mut p, 60, 0.0, 1.0), add(&mut p, 65, 1.0, 2.0)];
    link(&mut p, ids[0], ids[1], Technique::Slide);
    assert_eq!(performance(&p, false).len(), 1);
    link(&mut p, ids[0], ids[1], Technique::ShiftSlide);
    let played = performance(&p, false);
    assert_eq!(played.len(), 2);
    assert_eq!(played[0].pitch_curve.last().map(|c| c.1), Some(5.0));
    assert!(played[1].pitch_curve.is_empty());
}

#[test]
fn slap_and_pop_are_louder_and_a_slide_marker_plays_as_a_note() {
    let mut p = project(8.0);
    let (a, b, d) = (add(&mut p, 60, 0.0, 1.0), add(&mut p, 62, 1.0, 2.0), add(&mut p, 55, 2.0, 3.0));
    note(&mut p, a).technique = Some(Technique::Slap);
    note(&mut p, b).technique = Some(Technique::Pop);
    assert!(performance(&p, false).iter().take(2).all(|n| n.velocity == T.slap_velocity && matches!(n.kind, Articulation::Slap | Articulation::Pop)));
    let c = add(&mut p, 57, 3.0, 4.0);
    note(&mut p, d).technique = Some(Technique::Dead);
    note(&mut p, d).link_to = Some(c);
    let ev: Vec<_> = performance(&p, false).into_iter().filter(|n| n.id == d || n.id == c).collect();
    assert_eq!(ev.len(), 1, "the marker and its note are one slide");
    assert_eq!((ev[0].kind, ev[0].velocity), (Articulation::Normal, T.velocity));
    assert!(ev[0].pitch_curve.iter().any(|&(_, st)| st != 0.0), "it slides");
}

#[test]
fn notes_carry_their_string_and_fret_and_the_tuning_applies() {
    let mut p = project(10.0);
    let m = p.measures[0].id;
    for (id, midi) in [(1, 45), (2, 45), (3, 30)] {
        p.notes.push(Note::new(id, midi, TimePos::at(m, f64::from(id as u8)), TimePos::at(m, f64::from(id as u8) + 0.5)));
    }
    p.notes[0].string_fret = Some((0, 5));
    p.notes[0].ghost = true;
    let tuned = PerformTuning { ghost_percent: 50, ..T };
    let played: Vec<_> = performance_with(&p, false, &tuned).iter().map(|n| (n.string, n.fret, n.velocity, n.ghost)).collect();
    // Unplaced: the lowest fret; below every string: the first.
    assert_eq!(played, [(0, 5, T.velocity / 2, true), (1, 0, T.velocity, false), (0, 0, T.velocity, false)]);
}
