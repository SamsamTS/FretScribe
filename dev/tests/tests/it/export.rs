//! Export: MusicXML structure, warnings and edge cases (public API only).

use fretscribe_core::{set_tempo_scoped, set_time_sig_scoped, GraceKind, GraceNote, Legato, LegatoLink, Note, Project, Propagation, Technique, TimePos, TimeSignature, Track, TrackRole};
use fretscribe_export::{export_musicxml, ExportOptions};

fn base(measures_secs: f64) -> Project {
    let mut p = Project::new(Track::new(1, "Alpha", TrackRole::Guitar), measures_secs, 120.0, TimeSignature::COMMON);
    p.tracks.push(Track::new(2, "Beta", TrackRole::Bass));
    p.tracks.push(Track::new(3, "Gamma", TrackRole::Drums));
    p
}

struct B<'a> {
    p: &'a mut Project,
}

impl B<'_> {
    fn note(&mut self, id: u64, midi: u8, sf: Option<(u8, u8)>, m: usize, from: f64, to: f64) -> &mut Note {
        let (a, b) = (self.p.measures[m].id, self.p.measures[m].id);
        let mut n = Note::new(id, midi, TimePos::at(a, from), TimePos::at(b, to));
        n.string_fret = sf;
        self.p.notes.push(n);
        self.p.notes.last_mut().unwrap()
    }
}

/// Every technique, a tuplet, a tie over a barline, a time signature and tempo change, and trailing empty measures.
fn rich() -> Project {
    let mut p = base(14.0);
    set_time_sig_scoped(&mut p.measures, 2, TimeSignature { numerator: 3, denominator: 4 }, Propagation::Single).unwrap();
    set_tempo_scoped(&mut p.measures, 2, 90.0, Propagation::Single).unwrap();
    p.tuning.open_strings = vec![38, 45, 50, 55, 59, 64];
    p.capo = 2;
    let mut b = B { p: &mut p };
    b.note(1, 52, Some((1, 7)), 0, 0.0, 1.0).technique = Some(Technique::Slide);
    b.p.notes[0].link_to = Some(2);
    b.note(2, 54, Some((1, 9)), 0, 1.0, 2.0);
    b.note(3, 52, Some((1, 7)), 0, 2.0, 3.0);
    b.note(4, 54, Some((1, 9)), 0, 3.0, 4.0).legato = Some(LegatoLink { kind: Legato::HammerOn, from: 3 });
    b.note(5, 57, Some((2, 7)), 1, 0.0, 1.0).technique = Some(Technique::Bend);
    b.p.notes.last_mut().unwrap().link_to = Some(6);
    b.note(6, 59, Some((2, 9)), 1, 1.0, 2.0).technique = Some(Technique::Bend);
    b.p.notes.last_mut().unwrap().link_to = Some(7);
    b.note(7, 57, Some((2, 7)), 1, 2.0, 3.0);
    b.note(8, 59, Some((2, 9)), 1, 2.9, 3.0).grace_of = Some(GraceNote { main: 9, kind: GraceKind::Acciaccatura, on_beat: false });
    // Ties over the barline into the 3/4 measure.
    let (m1, m2) = (b.p.measures[1].id, b.p.measures[2].id);
    let mut n = Note::new(9, 55, TimePos::at(m1, 3.0), TimePos::at(m2, 1.0));
    n.string_fret = Some((3, 0));
    n.vibrato = true;
    b.p.notes.push(n);
    for i in 0..3 {
        let third = 1.0 / 3.0;
        b.note(10 + i, 60, Some((4, 1)), 2, 1.0 + f64::from(i as u32) * third, 1.0 + (f64::from(i as u32) + 1.0) * third);
    }
    b.note(13, 64, Some((5, 0)), 2, 2.0, 3.0).technique = Some(Technique::Dead);
    b.p.notes.iter_mut().find(|n| n.id == 3).unwrap().ghost = true;
    p
}

fn xml(p: &Project, o: &ExportOptions) -> String {
    String::from_utf8(export_musicxml(p, o).bytes).unwrap()
}

fn count(s: &str, needle: &str) -> usize {
    s.matches(needle).count()
}

#[test]
fn musicxml_structure_and_techniques() {
    let p = rich();
    let x = xml(&p, &ExportOptions { trim_trailing: false, ..ExportOptions::default() });
    assert!(x.starts_with("<?xml") && x.contains("<score-partwise version=\"4.0\""));
    assert_eq!(count(&x, "<part id="), 1, "one part");
    for audio in ["Alpha", "Beta", "Gamma"] {
        assert!(!x.contains(audio), "audio tracks are not exported");
    }
    assert!(x.contains("<slide type=\"start\"/>") && x.contains("<slide type=\"stop\"/>"));
    assert!(x.contains("<hammer-on type=\"start\"/>") && x.contains("<hammer-on type=\"stop\"/>"));
    assert!(x.contains("<bend><bend-alter>2</bend-alter></bend>") && x.contains("<bend><bend-alter>-2</bend-alter><release/></bend>"), "bend and release");
    assert!(x.contains("<grace slash=\"yes\"/>"));
    assert!(x.contains("<time-modification>") && x.contains("<tuplet type=\"start\"") && x.contains("<tuplet type=\"stop\"/>"));
    assert!(x.contains("<tie type=\"start\"/>") && x.contains("<tie type=\"stop\"/>"));
    assert!(x.contains("<notehead parentheses=\"yes\">normal</notehead>"), "ghost note");
    assert!(x.contains("<notehead>x</notehead>") && x.contains("<wavy-line type=\"start\"/>"));
    assert!(x.contains("<beats>3</beats><beat-type>4</beat-type>"));
    assert!(x.contains("<link xlink:href=\"https://github.com/SamsamTS/FretScribe\"") && x.contains(">Made with FretScribe<"));
    assert!(x.contains("<sound tempo=\"120\"/>") && x.contains("<sound tempo=\"90\"/>"));
    assert!(x.contains("<capo>2</capo>") && x.contains("<tuning-step>D</tuning-step>"));
    assert!(x.contains("<string>5</string><fret>7</fret>"));
    assert_eq!(count(&x, "<measure number="), p.measures.len());
    assert!(x.rsplit("<measure number=").next().unwrap().contains("<rest measure=\"yes\"/>"), "empty measures hold a measure rest");
}

#[test]
fn eight_vb_and_tab_staff_follow_the_options() {
    let p = rich();
    let on = xml(&p, &ExportOptions::default());
    assert!(on.contains("<clef-octave-change>-1</clef-octave-change>"));
    let off = xml(&p, &ExportOptions { guitar_8vb: false, ..ExportOptions::default() });
    assert!(!off.contains("clef-octave-change"));
    assert_eq!(count(&on, "<staves>"), 0);
    let mut o = ExportOptions::default();
    o.musicxml.tab_staff = true;
    let tab = xml(&p, &o);
    assert!(tab.contains("<staves>2</staves>") && tab.contains("<sign>TAB</sign>") && tab.contains("<backup>"));
}

#[test]
fn strict_beats_changes_the_notation() {
    let mut p = base(4.0);
    let mut b = B { p: &mut p };
    b.note(1, 60, Some((1, 15)), 0, 1.0, 3.0);
    let strict = xml(&p, &ExportOptions::default());
    let loose = xml(&p, &ExportOptions { strict_beats: false, ..ExportOptions::default() });
    assert_ne!(strict, loose);
    assert!(count(&strict, "<tie type=\"start\"/>") > count(&loose, "<tie type=\"start\"/>"));
}

#[test]
fn title_and_artist_are_escaped() {
    let o = ExportOptions { title: "A & <B> \"C\"".into(), artist: "Zoë\u{1}".into(), ..ExportOptions::default() };
    let x = xml(&rich(), &o);
    assert!(x.contains("<work-title>A &amp; &lt;B&gt; &quot;C&quot;</work-title>"));
    assert!(x.contains("<creator type=\"composer\">Zoë</creator>"));
}

#[test]
fn empty_project_and_unplaced_notes_do_not_panic() {
    let empty = Project::new(Track::new(1, "a", TrackRole::Guitar), 0.0, 120.0, TimeSignature::COMMON);
    let e = export_musicxml(&empty, &ExportOptions::default());
    assert!(String::from_utf8(e.bytes).unwrap().contains("<measure number=\"1\">"));
    let mut p = base(4.0);
    B { p: &mut p }.note(1, 60, None, 0, 0.0, 1.0);
    let e = export_musicxml(&p, &ExportOptions::default());
    let x = String::from_utf8(e.bytes).unwrap();
    assert!(!x.contains("<technical>"));
    assert!(e.warnings.iter().any(|w| w.contains("without a string/fret") && w.contains("(1)")));
}

#[test]
fn reference_pitch_warns_only_off_440() {
    let mut p = base(4.0);
    assert!(export_musicxml(&p, &ExportOptions::default()).warnings.is_empty());
    p.reference_hz = 432.0;
    let w = export_musicxml(&p, &ExportOptions::default()).warnings;
    assert_eq!(w.len(), 1);
    assert!(w[0].contains("432"));
    assert_eq!(fretscribe_export::known_losses(&p), w);
}

/// Needs the MusicXML 4.0 schema in `MUSICXML_XSD` (musicxml.xsd with xlink.xsd and xml.xsd beside it) and `xmllint`.
#[test]
#[ignore]
fn musicxml_validates_against_the_xsd() {
    let xsd = std::env::var("MUSICXML_XSD").expect("MUSICXML_XSD");
    let dir = std::env::temp_dir().join("fretscribe_xsd_check");
    std::fs::create_dir_all(&dir).unwrap();
    let mut tab = ExportOptions::default();
    tab.musicxml.tab_staff = true;
    for (name, o) in [("plain", ExportOptions::default()), ("tab", tab)] {
        let path = dir.join(format!("{name}.musicxml"));
        std::fs::write(&path, export_musicxml(&rich(), &o).bytes).unwrap();
        let out = std::process::Command::new("xmllint").args(["--noout", "--schema", &xsd]).arg(&path).output().unwrap();
        assert!(out.status.success(), "{name}: {}", String::from_utf8_lossy(&out.stderr));
    }
}

fn gp(p: &Project, o: &ExportOptions) -> guitarpro::Song {
    let e = fretscribe_export::export_gp5(p, o).expect("export");
    let mut song = guitarpro::Song::default();
    song.read_gp5(&e.bytes).expect("re-read");
    song
}

#[test]
fn gp5_round_trip() {
    let p = rich();
    let o = ExportOptions { title: "Tïtle".into(), artist: "Art".into(), trim_trailing: false, ..ExportOptions::default() };
    let s = gp(&p, &o);
    assert_eq!((s.name.as_str(), s.artist.as_str(), s.tempo), ("Tïtle", "Art", 120));
    assert_eq!(s.tracks.len(), 1);
    let t = &s.tracks[0];
    assert_eq!(t.offset, 2);
    assert_eq!(t.strings.iter().map(|x| x.1).collect::<Vec<_>>(), vec![64, 59, 55, 50, 45, 38], "highest string first");
    assert_eq!(t.measures.len(), p.measures.len());
    let ts = |i: usize| (s.measure_headers[i].time_signature.numerator, s.measure_headers[i].time_signature.denominator.value);
    assert_eq!((ts(0), ts(2)), ((4, 4), (3, 4)));
    let beats = |m: usize| t.measures[m].voices[0].beats.iter().filter(|b| !b.notes.is_empty()).collect::<Vec<_>>();
    // Measure 1: slide, then hammer-on. GP strings count from the highest: model string 1 -> 5, frets are relative to the capo.
    let m1 = beats(0);
    assert_eq!(m1.len(), 4);
    assert_eq!((m1[0].notes[0].string, m1[0].notes[0].value), (5, 5));
    assert!(m1[0].notes[0].effect.slides.contains(&guitarpro::SlideType::LegatoSlideTo));
    assert!(m1[2].notes[0].effect.hammer);
    // Measure 2: bend and release on the head note, its follow-up notes are ties.
    let m2 = beats(1);
    let bend = m2[0].notes[0].effect.bend.as_ref().expect("bend");
    let pts = |b: &guitarpro::Beat| b.notes[0].effect.bend.as_ref().map(|e| e.points.iter().map(|p| (p.position, p.value)).collect::<Vec<_>>());
    // Every beat of the chain has a graph of its own: the bend note bends over its whole length, the next note holds.
    assert_eq!(bend.kind, guitarpro::BendType::Bend);
    assert_eq!((pts(m2[0]), pts(m2[1])), (Some(vec![(0, 0), (12, 4)]), Some(vec![(0, 4), (12, 0)])));
    assert_eq!(m2[1].notes[0].kind, guitarpro::NoteType::Tie);
    assert!(m2.iter().any(|b| b.notes[0].effect.grace.is_some()));
    // Measure 3 (3/4): tie from the previous measure, a triplet and a dead note.
    let m3 = beats(2);
    assert_eq!(m3[0].notes[0].kind, guitarpro::NoteType::Tie);
    assert_eq!(m3.iter().filter(|b| b.duration.tuplet_enters == 3 && b.duration.tuplet_times == 2).count(), 3);
    assert!(m3.iter().any(|b| b.notes[0].kind == guitarpro::NoteType::Dead));
    // Trailing empty measures stay empty.
    assert!(t.measures.last().unwrap().voices[0].beats.iter().all(|b| b.notes.is_empty()));
}

#[test]
fn gp5_tempo_change_is_written() {
    let s = gp(&rich(), &ExportOptions::default());
    let changes: Vec<u8> = s.tracks[0].measures.iter().flat_map(|m| m.voices[0].beats.iter()).filter_map(|b| b.effect.mix_table_change.as_ref()?.tempo.as_ref().map(|t| t.value)).collect();
    assert!(changes.contains(&90), "{changes:?}");
}

#[test]
fn gp5_empty_project_unplaced_notes_and_warnings() {
    let empty = Project::new(Track::new(1, "a", TrackRole::Guitar), 0.0, 120.0, TimeSignature::COMMON);
    assert!(fretscribe_export::export_gp5(&empty, &ExportOptions::default()).is_ok());
    let mut p = base(4.0);
    B { p: &mut p }.note(1, 60, None, 0, 0.0, 1.0);
    let e = fretscribe_export::export_gp5(&p, &ExportOptions::default()).unwrap();
    assert!(e.warnings.iter().any(|w| w.contains("left out")));
    assert!(fretscribe_export::export_gp5(&base(4.0), &ExportOptions::default()).unwrap().warnings.is_empty());
    p.reference_hz = 432.0;
    assert!(fretscribe_export::export_gp5(&p, &ExportOptions::default()).unwrap().warnings.iter().any(|w| w.contains("432")));
}

#[test]
fn small_tempo_variations_are_not_tempo_changes() {
    let mut p = base(8.0);
    let tol = ExportOptions { trim_trailing: false, ..ExportOptions::default() };
    for (i, bpm) in [100.0, 104.0, 108.0, 150.0].into_iter().enumerate() {
        set_tempo_scoped(&mut p.measures, i, bpm, Propagation::Single).unwrap();
    }
    B { p: &mut p }.note(1, 60, Some((1, 15)), 0, 0.0, 1.0);
    let x = xml(&p, &tol);
    assert_eq!(count(&x, "<sound tempo="), 2, "100, 104 and 108 share their average, then 150");
    assert!(x.contains("<sound tempo=\"104\"/>"));
    assert!(x.contains("<sound tempo=\"150\"/>"));
    let strict = xml(&p, &ExportOptions { tempo_tolerance_pct: 0.0, ..tol.clone() });
    assert_eq!(count(&strict, "<sound tempo="), 4);
    let gp = gp(&p, &tol);
    let changes = gp.tracks[0].measures.iter().flat_map(|m| m.voices[0].beats.iter()).filter(|b| b.effect.mix_table_change.is_some()).count();
    assert_eq!(changes, 1);
}

/// A chain that first goes down starts bent: the written note is the pitch it releases to.
#[test]
fn a_downward_first_bend_is_a_pre_bend() {
    let mut p = base(4.0);
    p.tuning.open_strings = vec![40, 45, 50, 55, 59, 64];
    let mut b = B { p: &mut p };
    b.note(1, 59, Some((2, 9)), 0, 0.0, 1.0).technique = Some(Technique::Bend);
    b.p.notes[0].link_to = Some(2);
    b.note(2, 57, Some((2, 7)), 0, 1.0, 2.0);
    let x = xml(&p, &ExportOptions::default());
    assert!(x.contains("<bend><bend-alter>2</bend-alter><pre-bend/></bend>") && x.contains("<bend><bend-alter>-2</bend-alter><release/></bend>"), "{x}");
    assert!(x.contains("<string>4</string><fret>7</fret>") && !x.contains("<fret>9</fret>"));
    let s = gp(&p, &ExportOptions::default());
    let n = s.tracks[0].measures[0].voices[0].beats.iter().flat_map(|b| &b.notes).next().unwrap();
    assert_eq!((n.string, n.value), (4, 7));
    let bend = n.effect.bend.as_ref().unwrap();
    assert_eq!(bend.kind, guitarpro::BendType::PrebendRelease);
    assert_eq!(bend.points.iter().map(|p| (p.position, p.value)).collect::<Vec<_>>(), vec![(0, 4), (12, 0)]);
}

/// A pre-bend note is written as the note it bends from (its string and fret), whether the bend then holds, releases or goes on.
#[test]
fn a_pre_bend_note_is_written_at_its_fretted_pitch() {
    for (to, bends, points) in [
        (None, "<bend><bend-alter>2</bend-alter><pre-bend/></bend></technical>", vec![(0, 4), (12, 4)]),
        (Some(57), "<bend><bend-alter>-2</bend-alter><release/></bend>", vec![(0, 4), (12, 0)]),
        (Some(61), "<bend><bend-alter>2</bend-alter></bend>", vec![(0, 4), (12, 8)]),
    ] {
        let mut p = base(4.0);
        p.tuning.open_strings = vec![40, 45, 50, 55, 59, 64];
        let mut b = B { p: &mut p };
        b.note(1, 59, Some((2, 9)), 0, 0.0, 1.0);
        if let Some(m) = to {
            b.p.notes[0].technique = Some(Technique::Bend);
            b.p.notes[0].link_to = Some(2);
            b.note(2, m, Some((2, m - 50)), 0, 1.0, 2.0);
        }
        let g = p.add_pre_bend(1, None).unwrap();
        p.notes.iter_mut().find(|n| n.id == g).unwrap().string_fret = Some((2, 7));
        let x = xml(&p, &ExportOptions::default());
        assert!(x.contains("<pre-bend/>") && x.contains(bends), "{x}");
        assert!(x.contains("<string>4</string><fret>7</fret>") && !x.contains("<grace") && !x.contains("<fret>9</fret>"), "{x}");
        let n = gp(&p, &ExportOptions::default()).tracks[0].measures[0].voices[0].beats.iter().flat_map(|b| &b.notes).next().unwrap().clone();
        assert_eq!((n.string, n.value), (4, 7));
        let bend = n.effect.bend.unwrap();
        assert_eq!(bend.points.iter().map(|p| (p.position, p.value)).collect::<Vec<_>>(), points);
    }
}

fn bar_ticks(x: &str, n: usize) -> i64 {
    let m = x.split(&format!("<measure number=\"{n}\"")).nth(1).unwrap().split("</measure>").next().unwrap();
    m.split("<note>").skip(1).filter(|t| !t.contains("<grace") && !t.contains("<chord/>")).map(|t| t.split("<duration>").nth(1).unwrap().split('<').next().unwrap().parse::<i64>().unwrap()).sum()
}

/// Several graces stay graces in MusicXML and Guitar Pro 7; Guitar Pro 5 has one per note, so they become regular notes there.
#[test]
fn a_grace_note_inside_a_triplet_is_a_triplet_in_gp7() {
    let mut p = base(4.0);
    p.tuning.open_strings = vec![40, 45, 50, 55, 59, 64];
    let m = p.measures[0].id;
    let mut b = B { p: &mut p };
    let n = b.note(1, 64, Some((5, 0)), 0, 1.0, 1.0);
    n.end = TimePos::new(m, 51);
    n.grace_of = Some(GraceNote { main: 2, kind: GraceKind::Appoggiatura, on_beat: false });
    for (id, s) in [(2, 1.0), (3, 1.0 + 1.0 / 3.0), (4, 1.0 + 2.0 / 3.0)] {
        b.note(id, 67, Some((5, 3)), 0, s, s + 1.0 / 3.0);
    }
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(fretscribe_export::export_gp(&p, &ExportOptions::default()).unwrap().bytes)).unwrap();
    let mut gpif = String::new();
    std::io::Read::read_to_string(&mut z.by_name("Content/score.gpif").unwrap(), &mut gpif).unwrap();
    let after = &gpif[gpif.find("<GraceNotes>").expect("a grace beat")..];
    let rhythm = after.split("<Rhythm ref=\"").nth(1).unwrap().split('"').next().unwrap();
    let def = gpif.split(&format!("<Rhythm id=\"{rhythm}\">")).nth(1).unwrap().split("</Rhythm>").next().unwrap();
    assert!(def.contains("PrimaryTuplet"), "{def}");
}

#[test]
fn several_graces_stay_graces_except_in_gp5() {
    let mut p = base(4.0);
    p.tuning.open_strings = vec![40, 45, 50, 55, 59, 64];
    let m = p.measures[0].id;
    let mut b = B { p: &mut p };
    let on_beat = GraceNote { main: 3, kind: GraceKind::Appoggiatura, on_beat: false };
    for (id, midi, fret, end) in [(1, 64, 0, 50), (2, 66, 2, 52)] {
        let n = b.note(id, midi, Some((5, fret)), 0, 1.0, 1.0);
        n.end = TimePos::new(m, end);
        n.grace_of = Some(on_beat);
    }
    b.note(3, 67, Some((5, 3)), 0, 1.0, 2.0).legato = Some(LegatoLink { kind: Legato::HammerOn, from: 2 });
    let x = xml(&p, &ExportOptions::default());
    assert_eq!(count(&x, "<grace"), 2);
    assert_eq!(bar_ticks(&x, 1), 192);
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(fretscribe_export::export_gp(&p, &ExportOptions::default()).unwrap().bytes)).unwrap();
    let mut gpif = String::new();
    std::io::Read::read_to_string(&mut z.by_name("Content/score.gpif").unwrap(), &mut gpif).unwrap();
    assert_eq!(count(&gpif, "<GraceNotes>"), 2);
    // The graces keep the short length they have in the editor, not a fixed one.
    assert_eq!(x.matches("<type>64th</type>").count(), 2);
    let g = gp(&p, &ExportOptions::default());
    let beats = &g.tracks[0].measures[0].voices[0].beats;
    assert!(beats.iter().all(|b| b.notes.iter().all(|n| n.effect.grace.is_none())));
    assert!(beats.iter().any(|b| b.notes.iter().any(|n| n.effect.hammer)));
}

#[test]
fn trailing_empty_measures_are_optional_and_empty_ones_hold_a_rest() {
    let mut p = base(8.0);
    B { p: &mut p }.note(1, 60, Some((1, 15)), 0, 0.0, 1.0);
    let x = xml(&p, &ExportOptions::default());
    assert_eq!(count(&x, "<measure number="), 1);
    let all = xml(&p, &ExportOptions { trim_trailing: false, ..ExportOptions::default() });
    assert!(count(&all, "<measure number=") > 1);
    assert_eq!(bar_ticks(&all, 2), 192, "an empty measure is a measure rest");
    assert_eq!(gp(&p, &ExportOptions::default()).tracks[0].measures.len(), 1);
}

/// Guitar Pro has no double dots: each measure must still add up.
#[test]
fn gp5_measures_keep_their_length_with_double_dotted_values() {
    let mut p = base(2.0);
    let mut b = B { p: &mut p };
    b.note(1, 60, Some((1, 5)), 0, 0.0, 0.875);
    b.note(2, 62, Some((1, 7)), 0, 0.875, 2.0);
    let g = gp(&p, &ExportOptions::default());
    for m in &g.tracks[0].measures {
        let ticks: i64 = m.voices[0]
            .beats
            .iter()
            .map(|b| {
                let d = &b.duration;
                let t = 192 / i64::from(d.value) * if d.dotted { 3 } else { 2 } / 2;
                t * i64::from(d.tuplet_times) / i64::from(d.tuplet_enters)
            })
            .sum();
        assert_eq!(ticks, 192);
    }
}

#[test]
fn gp5_names_its_tempo_properly_and_carries_the_credit() {
    let mut p = base(2.0);
    B { p: &mut p }.note(1, 59, Some((2, 9)), 0, 0.0, 1.0);
    let g = fretscribe_export::export_gp5(&p, &ExportOptions::default()).unwrap();
    assert!(g.bytes.windows(9).any(|w| w == b"\x08Moderate"), "length byte before the tempo name");
    assert!(g.bytes.windows(12).any(|w| w == b"Made with Fr"));
    assert!(g.bytes.windows(8).any(|w| w == b"\x07%title%"), "page setup strings carry their byte length too (TuxGuitar hangs otherwise)");
}

#[test]
fn gp7_file_is_a_zip_with_the_guitar_pro_layout() {
    use std::io::Read;
    let p = rich();
    let o = ExportOptions { title: "Tïtle".into(), artist: "Art".into(), trim_trailing: false, ..ExportOptions::default() };
    let e = fretscribe_export::export_gp(&p, &o).expect("export");
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(&e.bytes)).expect("zip");
    let mut names: Vec<String> = z.file_names().map(|n| n.unwrap().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["Content/score.gpif", "VERSION"]);
    let mut xml = String::new();
    z.by_name("Content/score.gpif").unwrap().read_to_string(&mut xml).unwrap();
    assert!(xml.contains("<Title><![CDATA[Tïtle]]></Title>") && xml.contains("<Artist><![CDATA[Art]]></Artist>"));
    assert_eq!(xml.matches("<MasterBar>").count(), p.measures.len());
    assert!(xml.contains("<GPVersion>") && xml.contains("<Staves>") && xml.contains("name=\"ConcertPitch\"") && xml.contains("name=\"TransposedPitch\"") && xml.contains("name=\"Midi\""));
    assert!(xml.contains("<GraceNotes>BeforeBeat</GraceNotes>"), "the grace note is a beat of its own");
    // A bend is `Bended` with Guitar Pro's end points: a note's own move is over by its middle.
    assert!(xml.contains("<Property name=\"Bended\">") && xml.contains("<Property name=\"BendDestinationOffset\"><Float>50</Float>"));
}

#[test]
fn a_brush_stroke_is_written_as_one_chord_with_an_arpeggio_mark_on_every_note() {
    use fretscribe_core::{GraceKind, Note, TimePos};
    let mut p = Project::new(Track::new(1, "A", TrackRole::Guitar), 10.0, 120.0, TimeSignature::COMMON);
    let m = p.measures[0].id;
    for (i, (midi, sf)) in [(40u8, (0u8, 0u8)), (45, (1, 0)), (50, (2, 0))].into_iter().enumerate() {
        let mut n = Note::new(i as u64 + 1, midi, TimePos::at(m, 1.0), TimePos::at(m, 2.0));
        n.string_fret = Some(sf);
        p.notes.push(n);
    }
    let plain = String::from_utf8(export_musicxml(&p, &ExportOptions::default()).bytes).unwrap();
    p.stroke_selection(&[1, 2, 3], Some(GraceKind::StrokeDown)).unwrap();
    let xml = String::from_utf8(export_musicxml(&p, &ExportOptions::default()).bytes).unwrap();
    assert_eq!(xml.matches("<arpeggiate direction=\"down\"/>").count(), 3);
    assert_eq!(xml.matches("<chord/>").count(), plain.matches("<chord/>").count());
    assert_eq!(xml.replace("<arpeggiate direction=\"down\"/>", "").replace("<notations></notations>", ""), plain.replace("<notations></notations>", ""));
    // Guitar Pro 7 keeps the stroke as a beat property with its speed (1920 / note value) and a start-on-the-beat flag.
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(fretscribe_export::export_gp(&p, &ExportOptions::default()).unwrap().bytes)).unwrap();
    let mut gpif = String::new();
    std::io::Read::read_to_string(&mut z.by_name("Content/score.gpif").unwrap(), &mut gpif).unwrap();
    assert!(gpif.contains("<Property name=\"Brush\"><Direction>Down</Direction></Property>") && gpif.contains("<XProperty id=\"687935489\"><Int>"));
    // A chord name is a text over the beat.
    let named = ExportOptions { chords: true, chord_names: vec![(p.measures[0].start_sec + 0.5, "Am/G".into())], ..ExportOptions::default() };
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(fretscribe_export::export_gp(&p, &named).unwrap().bytes)).unwrap();
    gpif.clear();
    std::io::Read::read_to_string(&mut z.by_name("Content/score.gpif").unwrap(), &mut gpif).unwrap();
    assert!(gpif.contains("<FreeText>Am/G</FreeText>"));
}

/// Measures 1-2 repeated `plays` times, a note in each, in a project of 3 + 2 * `plays`... measures.
fn repeated(plays: u8) -> Project {
    let mut p = base(48.0);
    for (i, midi) in [52, 54].into_iter().enumerate() {
        B { p: &mut p }.note(1 + i as u64, midi, Some((1, midi - 45)), i, 0.0, 1.0);
    }
    p.copy_measures(2, &[0, 1], usize::from(plays) - 1, None, None).unwrap();
    p
}

#[test]
fn a_repeat_is_written_as_bars_and_its_copies_are_left_out() {
    let p = repeated(3);
    let out = export_musicxml(&p, &ExportOptions::default());
    let xml = String::from_utf8(out.bytes).unwrap();
    assert_eq!(count(&xml, "<measure "), 2, "{xml}");
    assert_eq!((count(&xml, "<repeat direction=\"forward\"/>"), count(&xml, "<repeat direction=\"backward\" times=\"3\"/>")), (1, 1));
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    // Written out: every pass is a measure with the notes of its source.
    let all = String::from_utf8(export_musicxml(&p, &ExportOptions { expand_repeats: true, ..ExportOptions::default() }).bytes).unwrap();
    assert_eq!((count(&all, "<measure "), count(&all, "<repeat ")), (6, 0));
    assert_eq!(count(&all, "<fret>7</fret>"), 3);
}

#[test]
fn an_ending_only_on_the_first_pass_gets_its_bracket() {
    // A third measure before the block comes back.
    let mut p = base(48.0);
    for (i, midi) in [52, 54, 55].into_iter().enumerate() {
        B { p: &mut p }.note(1 + i as u64, midi, Some((1, midi - 45)), i, 0.0, 1.0);
    }
    p.copy_measures(3, &[0, 1], 1, None, None).unwrap();
    let xml = String::from_utf8(export_musicxml(&p, &ExportOptions::default()).bytes).unwrap();
    assert_eq!(count(&xml, "<ending number=\"1\" type=\"start\"/>"), 1, "{xml}");
    assert_eq!(count(&xml, "<ending number=\"1\" type=\"stop\"/>"), 1);
    assert_eq!(count(&xml, "<repeat direction=\"backward\" times=\"2\"/>"), 1);
}

/// A hammer-on into the first pass only, where the wrap meets one pitch: Guitar Pro marks both passes
/// alike, so the repeat is still written.
#[test]
fn a_legato_into_one_pass_of_a_repeat_keeps_the_repeat() {
    let mut p = base(48.0);
    for (id, midi, m, beat) in [(1, 52, 0, 3.0), (2, 54, 1, 0.0), (3, 54, 2, 3.0)] {
        B { p: &mut p }.note(id, midi, Some((1, midi - 45)), m, beat, beat + 1.0);
    }
    p.notes[1].legato = Some(LegatoLink { from: 1, kind: Legato::HammerOn });
    p.copy_measures(3, &[1, 2], 1, None, None).unwrap();
    let file = fretscribe_export::export_gp(&p, &ExportOptions::default()).unwrap().bytes;
    let back = fretscribe_import::import(&file, fretscribe_import::Format::detect(&file, "gp").unwrap(), &Default::default()).unwrap().project;
    assert_eq!((back.measures.iter().filter(|m| m.repeat_of.is_some()).count(), back.notes.len()), (2, 3));
    assert_eq!(fretscribe_core::repeat::expand(&back).project.notes.iter().filter(|n| n.legato.is_some()).count(), 1);
}

#[test]
fn a_shared_bar_after_an_ending_plays_on_every_pass_of_the_gp_file() {
    // x a y, x b y: the closing y follows the ending of b.
    let mut p = base(48.0);
    for (id, midi, m) in [(1, 52, 0), (2, 53, 1), (3, 54, 2), (4, 55, 4)] {
        B { p: &mut p }.note(id, midi, Some((1, midi - 45)), m, 0.0, 1.0);
    }
    p.copy_measures(3, &[0], 1, None, None).unwrap();
    p.copy_measures(5, &[2], 1, None, None).unwrap();
    let file = fretscribe_export::export_gp(&p, &ExportOptions::default()).unwrap().bytes;
    let back = fretscribe_import::import(&file, fretscribe_import::Format::detect(&file, "gp").unwrap(), &Default::default()).unwrap().project;
    let mut played = fretscribe_core::repeat::expand(&back).project.notes;
    played.sort_by_key(|n| back.measures.iter().position(|m| m.id == n.start.measure));
    assert_eq!(played.iter().map(|n| n.midi).collect::<Vec<_>>(), [52, 53, 54, 52, 55, 54]);
    assert!(back.measures.iter().any(|m| m.repeat_of.is_some()));
}
