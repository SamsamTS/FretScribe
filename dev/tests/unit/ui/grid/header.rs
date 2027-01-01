use super::header::*;
use super::{repeat_controls, GridEvent};
use fretscribe_core::repeat::{self, Side};
use fretscribe_core::{Measure, NotePolicy, Project, TimeSignature, Track, TrackRole};

const FOLLOW: NotePolicy = NotePolicy::FollowGrid;

fn measures(tempos: &[f64]) -> Vec<Measure> {
    tempos.iter().enumerate().map(|(i, &t)| Measure::new(i as u64 + 1, i as f64 * 2.0, t, TimeSignature::COMMON)).collect()
}

#[test]
fn items_are_dropped_by_priority_as_a_strict_prefix() {
    use Item::{LetRing, Lock, Number, Overflow, Tempo, TimeSig};
    let widths = [30.0, 0.0, 40.0, 80.0, 26.0, 0.0, 0.0, 26.0, 26.0];
    let shown = |avail| Item::ALL.into_iter().filter(|&i| visible_items(avail, &widths)[i as usize]).collect::<Vec<_>>();
    assert_eq!(shown(45.0), []);
    assert_eq!(shown(46.0), [Number]);
    assert_eq!(shown(76.0), [Number, Overflow]);
    assert_eq!(shown(106.0), [Number, Lock, Overflow]);
    assert_eq!(shown(150.0), [Number, TimeSig, Lock, Overflow]);
    assert_eq!(shown(233.0), [Number, TimeSig, Lock, Overflow], "the tempo does not fit yet");
    assert_eq!(shown(234.0), [Number, TimeSig, Tempo, Lock, Overflow]);
    assert_eq!(shown(264.0), [Number, TimeSig, Tempo, LetRing, Lock, Overflow]);
}

#[test]
fn popup_text_is_validated() {
    let tempo = |t| Field::Tempo.event(t, 2, true, FOLLOW);
    assert_eq!(tempo(" 72.4 "), Some(GridEvent::TempoApplied { index: 2, bpm: 72.4, propagate: true, policy: FOLLOW }));
    assert!(["", "abc", "9", "501", "NaN"].into_iter().all(|t| tempo(t).is_none()));
    let sig = |t| Field::TimeSig.event(t, 0, false, FOLLOW);
    assert_eq!(sig("7 / 8"), Some(GridEvent::TimeSigApplied { index: 0, sig: TimeSignature::new(7, 8), propagate: false, policy: FOLLOW }));
    assert!(["", "4", "4/3", "0/4", "4/4/4", "300/4"].into_iter().all(|t| sig(t).is_none()));
}

#[test]
fn the_hint_counts_identical_followers_up_to_a_lock() {
    let mut ms = measures(&[70.0, 70.0, 70.0, 90.0, 70.0]);
    assert_eq!(Field::Tempo.following(&ms, 0), 2);
    assert_eq!(Field::TimeSig.following(&ms, 0), 4);
    ms[2].locked = true;
    assert_eq!(Field::Tempo.following(&ms, 0), 1);
    assert_eq!(Field::TimeSig.following(&ms, 0), 1);
}

#[test]
fn toggles_report_the_inverted_flag() {
    let m = &measures(&[120.0])[0];
    let event = |item, ctrl| toggle_event(item, 0, m, ctrl);
    assert_eq!(event(Item::LetRing, true), Some(GridEvent::LetRingToggled { index: 0, on: true, propagate: true }));
    assert_eq!(event(Item::Lock, true), Some(GridEvent::LockToggled { index: 0, on: true, propagate: true }));
    assert_eq!(event(Item::Tempo, false), None);
}

#[test]
fn a_locked_measure_disables_signature_and_tempo() {
    let disabled: Vec<Item> = Item::ALL.into_iter().filter(|i| !i.enabled(true)).collect();
    assert_eq!(disabled, [Item::TimeSig, Item::Tempo]);
    assert!(Item::ALL.into_iter().all(|i| i.enabled(false)));
}

#[test]
fn confidence_colours_and_fitted_tempo() {
    use crate::theme::{CONFIDENCE_HIGH, CONFIDENCE_LOW, CONFIDENCE_MID};
    for (c, colour) in [(0.8, CONFIDENCE_HIGH), (0.79, CONFIDENCE_MID), (0.5, CONFIDENCE_MID), (0.49, CONFIDENCE_LOW)] {
        assert_eq!(confidence_color(c), colour, "{c}");
    }
    assert_eq!(fitted_suffix(94.0, 92.6).as_deref(), Some("(92.6)"));
    assert_eq!(fitted_suffix(70.0, 70.5).as_deref(), Some("(70.5)"));
    assert_eq!(fitted_suffix(70.0, 70.49), None);
}

#[test]
fn repeat_items_drop_the_repeat_marks_first_and_the_endings_last() {
    use Item::{Endings, Number, RepeatEnd, RepeatStart};
    let widths = [30.0, 26.0, 40.0, 80.0, 26.0, 26.0, 26.0, 26.0, 26.0];
    let shown = |avail| Item::ALL.into_iter().filter(|&i| visible_items(avail, &widths)[i as usize]).collect::<Vec<_>>();
    assert_eq!(shown(76.0), [Number, Endings]);
    assert!(shown(330.0).contains(&RepeatStart) && !shown(330.0).contains(&RepeatEnd));
    assert!(shown(360.0).contains(&RepeatEnd));
}

/// `||:`, `:||`, the endings button and the copy's source, one letter each.
fn layout(p: &Project) -> Vec<String> {
    let (sections, passes) = (repeat::sections(&p.measures), repeat::passes(&p.measures));
    (0..p.measures.len())
        .map(|i| {
            let b = repeat_buttons(&p.measures, &sections, &passes, i);
            let start = b.start.map(|on| if on { "S" } else { "s" });
            let end = b.end.map(|plays| plays.map_or("e".into(), |n| format!("E{n}")));
            let ending = b.ending.map(|label| format!("a{label}"));
            let copy = b.copy_of.map(|src| format!("c{src}"));
            [start.map(str::to_owned), end, ending, copy].into_iter().flatten().collect::<Vec<_>>().join(" ")
        })
        .collect()
}

#[test]
fn each_measure_shows_the_repeat_buttons_that_apply() {
    let mut p = Project::new(Track::new(1, "Guitar", TrackRole::Guitar), 12.0, 120.0, TimeSignature::COMMON);
    assert_eq!(layout(&p), ["s"; 6]);
    p.set_repeat_start(1, true).unwrap();
    assert_eq!(layout(&p), ["", "S e", "e", "e", "e", "e"]);
    p.set_repeat_end(2, Some(2), None).unwrap();
    assert_eq!(layout(&p), ["s", "S a", "E2 a", "a c1", "a c2", "s"]);
    p.set_pass(2, 2, false, None).unwrap();
    assert_eq!(layout(&p), ["s", "S a", "E2 a1", "a c1", "s", "s"]);
}

#[test]
fn repeat_events_edit_the_project_and_answer_conflicts() {
    let mut p = Project::new(Track::new(1, "Guitar", TrackRole::Guitar), 12.0, 120.0, TimeSignature::COMMON);
    let mut run = |e: GridEvent| e.apply(&mut p, false, None).unwrap().map(drop);
    run(GridEvent::RepeatStartToggled { index: 0, on: true }).unwrap();
    run(GridEvent::RepeatEndChanged { index: 0, plays: Some(2) }).unwrap();
    run(GridEvent::EndingAdded { index: 0, side: Side::After }).unwrap();
    run(GridEvent::PassToggled { index: 0, pass: 2, on: false }).unwrap_err();
    run(GridEvent::EndingRemoved { index: 1 }).unwrap();
    assert!(GridEvent::MeasureRevealRequested(0).apply(&mut p, false, None).is_none());
    assert_eq!((repeat_controls::stepped(2, -1), repeat_controls::stepped(16, 1), repeat_controls::stepped(2, 1)), (None, None, Some(3)));
}
