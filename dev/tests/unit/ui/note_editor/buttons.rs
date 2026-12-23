use super::super::testkit::*;
use super::*;
use fretscribe_core::LinkType;

fn enabled(p: &Project, ids: &[u64]) -> Vec<(&'static str, bool)> {
    let mut s = Selection::default();
    s.set(ids.to_vec());
    action_buttons(p, &s, &Keymap::default()).iter().map(|b| (b.label, b.enabled)).collect()
}

#[test]
fn buttons_follow_what_the_selection_allows() {
    let mut p = project();
    let (a, b, c) = (add(&mut p, 64, 0.0, 1.0), add(&mut p, 66, 1.0, 2.0), add(&mut p, 67, 2.0, 3.0));
    assert!(enabled(&p, &[a])
        .iter()
        .all(|(l, on)| *on == matches!(*l, "H/P" | "Grace" | "Copy" | "Cut" | "Paste" | "Delete" | "Dead" | "Harm" | "P.M." | "Vib" | "Ghost" | "Bend" | "Slide" | "Slap")));
    assert!(enabled(&p, &[a, b]).contains(&("Link", true)));
    p.link_notes(a, b, LinkType::Slide).unwrap();
    p.link_notes(b, c, LinkType::Slide).unwrap();
    let e = enabled(&p, &[a]);
    assert!(e.contains(&("Type", true)) && e.contains(&("Bridge", false)) && e.contains(&("To grace", true)));
    assert!(enabled(&p, &[a, b]).contains(&("Unlink", true)));
    assert!(enabled(&p, &[b]).contains(&("Bridge", true)));
    assert!(enabled(&p, &[]).iter().all(|(l, on)| !*on || matches!(*l, "Paste")));
    assert!(enabled(&p, &[]).contains(&("Brush", false)) && enabled(&p, &[a, b, c]).contains(&("Brush", true)));
    assert!(!enabled(&p, &[a]).iter().any(|(l, _)| *l == "Ring"));
}

#[test]
fn grace_button_follows_the_selection() {
    let mut p = project();
    let (a, b) = (add(&mut p, 64, 0.0, 1.0), add(&mut p, 66, 1.0, 2.0));
    assert!(enabled(&p, &[a]).contains(&("Grace", true)));
    p.link_notes(a, b, LinkType::Slide).unwrap();
    p.note_to_grace(a).unwrap();
    assert!(enabled(&p, &[a]).contains(&("Swap", true)));
}

#[test]
fn groups_cover_every_button() {
    let p = project();
    assert_eq!(action_buttons(&p, &Selection::default(), &Keymap::default()).len(), GROUPS.iter().sum::<usize>());
}

#[test]
fn tooltips_show_shortcuts() {
    let mut p = project();
    let a = add(&mut p, 64, 0.0, 1.0);
    let mut s = Selection::default();
    s.set(vec![a]);
    let b = action_buttons(&p, &s, &Keymap::default());
    assert_eq!(b[5].tooltip, "Delete and reconnect the neighbours (Shift+Delete)");
    assert_eq!((b[6].tooltip.ends_with("(H)"), b[14].tooltip.contains("(G) Shift+click")), (true, true));
    assert!(header_tools(&p, &s, &Keymap::default())[4].tooltip.contains("(L) Shift+click: unlink."));
}

#[test]
fn paste_is_always_on_copy_and_cut_need_a_selection() {
    let mut p = project();
    let a = add(&mut p, 64, 0.0, 1.0);
    let mut s = Selection::default();
    let on = |s: &Selection| action_buttons(&p, s, &Keymap::default()).iter().filter(|b| matches!(b.label, "Copy" | "Cut" | "Paste")).map(|b| b.enabled).collect::<Vec<_>>();
    assert_eq!(on(&s), [false, false, true]);
    s.set(vec![a]);
    assert_eq!(on(&s), [true, true, true]);
    assert_eq!(action_buttons(&p, &s, &Keymap::default())[2].tooltip, "Paste the copied notes (click to place them) (Ctrl+V)");
}

#[test]
fn shift_click_runs_the_shift_chord_action_of_the_feature() {
    let mut p = project();
    let (a, b) = (add(&mut p, 64, 0.0, 1.0), add(&mut p, 66, 1.0, 2.0));
    let mut s = Selection::default();
    s.set(vec![a, b]);
    let keys = Keymap::default();
    let of = |label: &str, buttons: &[ActionButton]| buttons.iter().find(|x| x.label == label).map(|x| (x.click_action(false), x.click_action(true))).unwrap();
    let buttons = action_buttons(&p, &s, &keys);
    assert_eq!(of("Link", &buttons), (NoteAction::LinkSelection, NoteAction::UnlinkSelection));
    assert_eq!(of("Brush", &buttons), (NoteAction::CycleBrush, NoteAction::FlipStrokeTiming));
    assert_eq!(of("Grace", &buttons), (NoteAction::Grace, NoteAction::FlipGraceTiming));
    assert_eq!(of("Slide", &buttons), (NoteAction::CycleSlide, NoteAction::CycleSlide), "no Shift action");
    assert!(buttons.iter().filter(|x| x.shift_action.is_some()).all(|x| x.tooltip.contains("Shift+click: ")));
    assert_eq!(of("Link", &header_tools(&p, &s, &keys)), (NoteAction::LinkHover, NoteAction::UnlinkSelection));
    p.link_notes(a, b, LinkType::Slide).unwrap();
    s.set(vec![a]);
    assert_eq!(of("Type", &action_buttons(&p, &s, &keys)), (NoteAction::CycleLinkType, NoteAction::UnlinkSelection));
    // Swap is already the shifted action itself, and the Shift chords are the keymap's.
    assert_eq!(keys.shortcut_label(NoteAction::FlipStrokeTiming).as_deref(), Some("Shift+D"));
}
