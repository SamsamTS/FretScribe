//! Import: round trip through both formats, golden files, robustness (public API only).

use fretscribe_core::{
    set_tempo_scoped, set_time_sig_scoped, GraceKind, GraceNote, Legato, LegatoLink, LinkType, Note, Project, Propagation, Technique, TimePos, TimeSignature, Track, TrackRole, TICKS_PER_BEAT,
};
use fretscribe_export::{export_gp, export_gp5, export_musicxml, ExportOptions};
use fretscribe_import::{import, inspect, Bars, Format, ImportOptions};

fn base(secs: f64) -> Project {
    Project::new(Track::new(1, "Alpha", TrackRole::Guitar), secs, 120.0, TimeSignature::COMMON)
}

fn put(p: &mut Project, id: u64, midi: u8, sf: Option<(u8, u8)>, m: usize, from: f64, to: f64) {
    let id_m = p.measures[m].id;
    let mut n = Note::new(id, midi, TimePos::at(id_m, from), TimePos::at(id_m, to));
    n.string_fret = sf;
    p.notes.push(n);
}

fn last(p: &mut Project) -> &mut Note {
    p.notes.last_mut().unwrap()
}

/// The export tests' rich project, plus a pre-bend, a pull-off, a grace on the beat and a harmonic.
fn rich() -> Project {
    let mut p = base(20.0);
    set_time_sig_scoped(&mut p.measures, 2, TimeSignature::new(3, 4), Propagation::Single).unwrap();
    set_tempo_scoped(&mut p.measures, 2, 90.0, Propagation::Single).unwrap();
    p.tuning.open_strings = vec![38, 45, 50, 55, 59, 64];
    p.capo = 2;
    put(&mut p, 1, 52, Some((1, 7)), 0, 0.0, 1.0);
    last(&mut p).technique = Some(Technique::Slide);
    last(&mut p).link_to = Some(2);
    put(&mut p, 2, 54, Some((1, 9)), 0, 1.0, 2.0);
    put(&mut p, 3, 52, Some((1, 7)), 0, 2.0, 3.0);
    put(&mut p, 4, 54, Some((1, 9)), 0, 3.0, 4.0);
    last(&mut p).legato = Some(LegatoLink { kind: Legato::HammerOn, from: 3 });
    put(&mut p, 5, 57, Some((2, 7)), 1, 0.0, 1.0);
    last(&mut p).technique = Some(Technique::Bend);
    last(&mut p).link_to = Some(6);
    put(&mut p, 6, 59, Some((2, 9)), 1, 1.0, 2.0);
    last(&mut p).technique = Some(Technique::Bend);
    last(&mut p).link_to = Some(7);
    put(&mut p, 7, 57, Some((2, 7)), 1, 2.0, 3.0);
    put(&mut p, 8, 59, Some((2, 9)), 1, 2.9, 3.0);
    last(&mut p).grace_of = Some(GraceNote { main: 9, kind: GraceKind::Acciaccatura, on_beat: false });
    let (m1, m2) = (p.measures[1].id, p.measures[2].id);
    let mut n = Note::new(9, 57, TimePos::at(m1, 3.0), TimePos::at(m2, 1.0));
    n.string_fret = Some((3, 2));
    n.vibrato = true;
    p.notes.push(n);
    for i in 0..3 {
        let t = f64::from(i);
        put(&mut p, 10 + u64::from(i as u32), 61, Some((4, 2)), 2, 1.0 + t / 3.0, 1.0 + (t + 1.0) / 3.0);
    }
    put(&mut p, 13, 66, Some((5, 2)), 2, 2.0, 3.0);
    last(&mut p).technique = Some(Technique::Dead);
    last(&mut p).ghost = true;
    p.notes.iter_mut().filter(|n| matches!(n.id, 3 | 11)).for_each(|n| n.ghost = true);
    // Pre-bend: starts bent, releases to the written note.
    put(&mut p, 14, 62, Some((2, 10)), 3, 0.0, 2.0);
    last(&mut p).technique = Some(Technique::Bend);
    last(&mut p).link_to = Some(15);
    put(&mut p, 15, 60, Some((2, 10)), 3, 2.0, 4.0);
    // Pull-off, grace on the beat, natural harmonic, palm mute.
    put(&mut p, 16, 62, Some((3, 7)), 4, 0.0, 1.0);
    put(&mut p, 17, 60, Some((3, 5)), 4, 1.0, 2.0);
    last(&mut p).legato = Some(LegatoLink { kind: Legato::PullOff, from: 16 });
    put(&mut p, 18, 64, Some((4, 5)), 4, 2.0, 4.0);
    put(&mut p, 19, 66, Some((4, 7)), 4, 2.0, 2.25);
    last(&mut p).grace_of = Some(GraceNote { main: 18, kind: GraceKind::Appoggiatura, on_beat: false });
    put(&mut p, 20, 64, Some((2, 14)), 5, 0.0, 2.0);
    last(&mut p).technique = Some(Technique::Harmonic);
    put(&mut p, 21, 57, Some((3, 2)), 5, 2.0, 4.0);
    last(&mut p).technique = Some(Technique::PalmMute);
    let g = p.add_pre_bend(14, None).unwrap();
    p.notes.iter_mut().find(|n| n.id == g).unwrap().string_fret = Some((2, 10));
    p
}

/// A busy invented project for the repeated round trips: links on grace notes, on the end of a bend chain, a tie then a slide, dead notes with a pitch of their own, an odd signature and tempo.
fn busy() -> Project {
    let mut p = base(40.0);
    set_time_sig_scoped(&mut p.measures, 5, TimeSignature::new(7, 8), Propagation::Single).unwrap();
    set_tempo_scoped(&mut p.measures, 3, 87.4, Propagation::Single).unwrap();
    let add = |p: &mut Project, midi: u8, sf: (u8, u8), m: usize, from: f64, to: f64| -> u64 {
        let id = p.notes.len() as u64 + 1;
        put(p, id, midi, Some(sf), m, from, to);
        id
    };
    // A hammer-on from a grace note on the beat, on every beat.
    for b in 0..4 {
        let main = p.notes.len() as u64 + 2;
        let g = add(&mut p, 66, (4, 7), 0, f64::from(b), f64::from(b) + 0.25);
        last(&mut p).grace_of = Some(GraceNote { main, kind: GraceKind::Appoggiatura, on_beat: false });
        add(&mut p, 68, (4, 9), 0, f64::from(b), f64::from(b) + 1.0);
        last(&mut p).legato = Some(LegatoLink { kind: Legato::HammerOn, from: g });
    }
    // A bend and release, then a pull-off from where it ends (twice, the second one shorter).
    for (m, len) in [(1, 0.5), (2, 0.25)] {
        let (a, b, c) = (p.notes.len() as u64 + 1, p.notes.len() as u64 + 2, p.notes.len() as u64 + 3);
        add(&mut p, 74, (5, 10), m, 1.0, 1.0 + len);
        (last(&mut p).technique, last(&mut p).link_to) = (Some(Technique::Bend), Some(b));
        add(&mut p, 76, (5, 10), m, 1.0 + len, 1.0 + len * 1.5);
        (last(&mut p).technique, last(&mut p).link_to) = (Some(Technique::Bend), Some(c));
        add(&mut p, 74, (5, 10), m, 1.0 + len * 1.5, 2.0);
        add(&mut p, 72, (5, 8), m, 2.0, 3.0);
        last(&mut p).legato = Some(LegatoLink { kind: Legato::PullOff, from: c });
        let _ = a;
    }
    // Dead notes whose pitch is not what their string and fret sound like.
    add(&mut p, 63, (3, 13), 2, 3.0, 3.1);
    last(&mut p).technique = Some(Technique::Dead);
    add(&mut p, 67, (4, 13), 2, 3.0, 3.1);
    last(&mut p).technique = Some(Technique::Dead);
    // A tie link, then a slide.
    let (a, b, c) = (p.notes.len() as u64 + 1, p.notes.len() as u64 + 2, p.notes.len() as u64 + 3);
    add(&mut p, 71, (4, 12), 3, 0.0, 1.0);
    (last(&mut p).technique, last(&mut p).link_to) = (Some(Technique::Tie), Some(b));
    add(&mut p, 71, (4, 12), 3, 1.0, 1.25);
    (last(&mut p).technique, last(&mut p).link_to) = (Some(Technique::Slide), Some(c));
    add(&mut p, 73, (4, 14), 3, 1.25, 2.0);
    let _ = a;
    // A slide from a grace note on the beat.
    let main = p.notes.len() as u64 + 2;
    add(&mut p, 58, (1, 13), 4, 0.0, 0.25);
    (last(&mut p).technique, last(&mut p).link_to, last(&mut p).grace_of) = (Some(Technique::Slide), Some(main), Some(GraceNote { main, kind: GraceKind::Appoggiatura, on_beat: false }));
    add(&mut p, 55, (1, 10), 4, 0.0, 1.0);
    // Seven eighths.
    for k in 0..7 {
        add(&mut p, 59 + k as u8, (2, 9 + k as u8), 5, f64::from(k) / 2.0, f64::from(k + 1) / 2.0);
    }
    p
}

/// What an import must reproduce; ids, `start_sec`, `locked_fret` and the length of grace notes may differ.
#[derive(Debug, PartialEq)]
struct Row {
    midi: u8,
    sf: Option<(u8, u8)>,
    span: Option<(i64, i64)>,
    tech: Option<Technique>,
    vibrato: bool,
    ghost: bool,
    link_at: Option<i64>,
    legato: Option<(Legato, i64)>,
    grace: Option<(GraceKind, i64)>,
    chain: Vec<(u8, i64)>,
}

fn rows(p: &Project, bend_times: bool) -> Vec<Row> {
    let mut at = vec![];
    let mut sum = 0;
    for m in &p.measures {
        at.push((m.id, sum));
        sum += (m.time_sig.beats() * TICKS_PER_BEAT as f64).round() as i64;
    }
    let abs = |t: TimePos| at.iter().find(|a| a.0 == t.measure).unwrap().1 + t.tick;
    let start_of = |id: u64| abs(p.note(id).unwrap().start);
    // A chain is one row: its head, the pitches of its steps (and when they start, if `bend_times`), and the end of its last note.
    let bends_into = |id: u64| p.notes.iter().find(|o| o.link_to == Some(id) && o.technique == Some(Technique::Bend));
    let head_of = |id: u64| {
        let mut h = p.note(id).unwrap();
        while let Some(prev) = bends_into(h.id) {
            h = prev;
        }
        h
    };
    let mut out: Vec<Row> = p
        .notes
        .iter()
        .filter(|n| bends_into(n.id).is_none())
        .map(|n| {
            let mut chain = vec![n];
            while let Some(next) = chain.last().filter(|c| c.technique == Some(Technique::Bend)).and_then(|c| c.link_to).and_then(|id| p.note(id)) {
                chain.push(next);
            }
            let last = chain[chain.len() - 1];
            let lowest = chain.iter().min_by_key(|c| c.midi).and_then(|c| c.string_fret);
            Row {
                // A dead note has no pitch in a file: it comes back as what its string and fret sound like.
                midi: if n.technique == Some(Technique::Dead) { 0 } else { n.midi },
                sf: if chain.len() > 1 { lowest } else { n.string_fret },
                span: n.grace_of.is_none().then(|| (abs(n.start), abs(last.end))),
                tech: last.technique,
                vibrato: n.vibrato,
                ghost: n.ghost,
                link_at: last.link_to.map(|id| abs(p.note(id).unwrap().start)),
                legato: n.legato.map(|l| (l.kind, abs(head_of(l.from).start))),
                grace: n.grace_of.map(|g| (g.kind, start_of(g.main))),
                chain: if chain.len() > 1 { chain.iter().map(|c| (c.midi, if bend_times { abs(c.start) } else { 0 })).collect() } else { Vec::new() },
            }
        })
        .collect();
    out.sort_by_key(|r| (r.span.map_or(i64::MAX, |s| s.0), r.midi, r.grace.map(|g| g.1)));
    out
}

fn same_grid(a: &Project, b: &Project) {
    assert_eq!(a.measures.len(), b.measures.len(), "measure count");
    for (x, y) in a.measures.iter().zip(&b.measures) {
        assert_eq!(x.time_sig, y.time_sig);
        assert!((x.tempo_bpm - y.tempo_bpm).abs() < 0.51, "tempo {} vs {}", x.tempo_bpm, y.tempo_bpm);
        assert_eq!(x.let_ring, y.let_ring);
    }
    assert_eq!((&a.tuning.open_strings, a.capo), (&b.tuning.open_strings, b.capo));
}

fn export_opts() -> ExportOptions {
    ExportOptions { title: "Round".into(), artist: "Trip".into(), trim_trailing: false, ..ExportOptions::default() }
}

fn check(back: &fretscribe_import::Import, original: &Project, bend_times: bool) {
    assert!(back.project.validate().is_ok());
    same_grid(original, &back.project);
    assert!(back.project.notes.iter().all(|n| n.string_fret.is_some()));
    let (mut a, mut b) = (rows(original, bend_times), rows(&back.project, bend_times));
    if bend_times {
        // Guitar Pro keeps a grace note's fret only: it is played on the string of its main note.
        for r in a.iter_mut().chain(b.iter_mut()).filter(|r| r.grace.is_some()) {
            (r.midi, r.sf) = (0, None);
        }
        for v in [&mut a, &mut b] {
            v.sort_by_key(|r| (r.span.map_or(i64::MAX, |s| s.0), r.midi, r.grace.map(|g| g.1)));
        }
    }
    assert_eq!(a.len(), b.len(), "note count");
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x, y);
    }
}

#[test]
fn round_trip_musicxml() {
    let p = rich();
    let x = export_musicxml(&p, &export_opts()).bytes;
    let back = import(&x, Format::MusicXml, &ImportOptions::default()).unwrap();
    check(&back, &p, false);
}

#[test]
fn round_trip_gp5() {
    let p = rich();
    let g = export_gp5(&p, &export_opts()).unwrap().bytes;
    let back = import(&g, Format::Gp, &ImportOptions::default()).unwrap();
    check(&back, &p, true);
}

#[test]
fn round_trip_gp7() {
    let p = rich();
    let g = export_gp(&p, &export_opts()).unwrap().bytes;
    assert_eq!(Format::detect(&g, "gp"), Some(Format::Gp));
    assert_eq!(inspect(&g, Format::Gp).unwrap().tracks.len(), 1);
    let back = import(&g, Format::Gp, &ImportOptions::default()).unwrap();
    check(&back, &p, true);
}

#[test]
fn ghost_graces_survive_musicxml_and_gp_writes_them() {
    let mut p = rich();
    let timed = |n: &Note| n.grace_of.is_some_and(|g| g.kind != GraceKind::PreBend);
    p.notes.iter_mut().filter(|n| timed(n)).for_each(|n| n.ghost = true);
    let x = export_musicxml(&p, &export_opts()).bytes;
    let back = import(&x, Format::MusicXml, &ImportOptions::default()).unwrap().project;
    assert!(back.notes.iter().filter(|n| timed(n)).all(|n| n.ghost));
    let gp5 = export_gp5(&p, &export_opts()).unwrap();
    assert!(gp5.warnings.iter().any(|w| w.contains("Ghost grace")), "{:?}", gp5.warnings);
    let gp = export_gp(&p, &export_opts()).unwrap();
    assert!(!gp.warnings.iter().any(|w| w.contains("Ghost")), "{:?}", gp.warnings);
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(gp.bytes)).unwrap();
    let mut gpif = String::new();
    std::io::Read::read_to_string(&mut z.by_name("Content/score.gpif").unwrap(), &mut gpif).unwrap();
    assert!(gpif.matches("<AntiAccent>Normal</AntiAccent>").count() >= p.notes.iter().filter(|n| n.grace_of.is_some()).count());
}

#[test]
fn tab_staff_only_supplies_string_and_fret() {
    let p = rich();
    let mut o = export_opts();
    o.musicxml.tab_staff = true;
    let back = import(&export_musicxml(&p, &o).bytes, Format::MusicXml, &ImportOptions::default()).unwrap();
    check(&back, &p, false);
}

#[test]
fn inspect_lists_the_track() {
    let p = rich();
    for (bytes, f) in [(export_musicxml(&p, &export_opts()).bytes, Format::MusicXml), (export_gp5(&p, &export_opts()).unwrap().bytes, Format::Gp)] {
        assert_eq!(Format::detect(&bytes, ""), Some(f));
        let i = inspect(&bytes, f).unwrap();
        assert_eq!((i.title.as_str(), i.artist.as_str()), ("Round", "Trip"));
        assert_eq!(i.tracks.len(), 1);
        assert_eq!((i.tracks[0].tuning.clone(), i.tracks[0].capo, i.tracks[0].percussion), (p.tuning.open_strings.clone(), 2, false));
    }
}

#[test]
fn bar_modes_on_a_bar_that_does_not_add_up() {
    // A 4/4 bar holding five beats, then a bar with one.
    let mut s = String::from("<score-partwise><part-list><score-part id=\"P1\"/></part-list><part id=\"P1\">");
    s += "<measure number=\"1\"><attributes><divisions>1</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>";
    for _ in 0..5 {
        s += "<note><pitch><step>E</step><octave>3</octave></pitch><duration>1</duration></note>";
    }
    s += "</measure><measure number=\"2\"><note><pitch><step>A</step><octave>3</octave></pitch><duration>1</duration></note></measure></part></score-partwise>";
    let run = |bars| import(s.as_bytes(), Format::MusicXml, &ImportOptions { bars, ..ImportOptions::default() }).unwrap().project;
    let change = run(Bars::Change);
    assert_eq!(change.measures[0].time_sig, TimeSignature::new(5, 4));
    assert_eq!(change.notes.len(), 6);
    let cut = run(Bars::Truncate);
    assert_eq!(cut.notes.len(), 5, "the fifth beat is dropped");
    assert_eq!(cut.measures[0].time_sig, TimeSignature::COMMON);
    let over = run(Bars::Overflow);
    assert_eq!(over.notes.len(), 6);
    let second_bar = over.measures[1].id;
    assert!(over.notes.iter().any(|n| n.start == TimePos::new(second_bar, 0)), "the fifth beat starts the second bar");
}

#[test]
fn tempo_can_be_left_out() {
    let p = rich();
    let x = export_musicxml(&p, &export_opts()).bytes;
    let o = ImportOptions { tempo: false, fixed_bpm: 100.0, ..ImportOptions::default() };
    assert!(import(&x, Format::MusicXml, &o).unwrap().project.measures.iter().all(|m| m.tempo_bpm == 100.0));
}

#[test]
fn damaged_input_is_an_error_never_a_panic() {
    let p = rich();
    let good = [(export_musicxml(&p, &export_opts()).bytes, Format::MusicXml), (export_gp5(&p, &export_opts()).unwrap().bytes, Format::Gp)];
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut seed = 12345_u64;
        let mut rnd = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize
        };
        for (bytes, f) in &good {
            let mut cases: Vec<Vec<u8>> = vec![vec![], vec![0], b"PK\x03\x04".to_vec(), bytes[..bytes.len() / 2].to_vec(), bytes[..20.min(bytes.len())].to_vec()];
            cases.extend((0..300).map(|_| (0..rnd() % 2000).map(|_| rnd() as u8).collect()));
            for _ in 0..300 {
                let mut b = bytes.clone();
                for _ in 0..1 + rnd() % 8 {
                    let i = rnd() % b.len();
                    b[i] = rnd() as u8;
                }
                cases.push(b);
            }
            for c in cases {
                let _ = inspect(&c, *f);
                let _ = import(&c, *f, &ImportOptions::default());
            }
        }
        tx.send(()).ok();
    });
    rx.recv_timeout(std::time::Duration::from_secs(120)).expect("no hang");
}

#[test]
fn files_from_another_writer() {
    for ext in ["gp3", "gp4", "gp5"] {
        let b = std::fs::read(format!("{}/fixtures/import/pygp.{ext}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let info = inspect(&b, Format::detect(&b, ext).unwrap()).unwrap();
        assert_eq!((info.title.as_str(), info.artist.as_str(), info.tracks[0].capo), ("Py title", "Py artist", 2), "{ext}");
        let p = import(&b, Format::Gp, &ImportOptions::default()).unwrap().project;
        let sigs: Vec<_> = p.measures.iter().map(|m| (m.time_sig.numerator, m.time_sig.denominator, m.tempo_bpm)).collect();
        assert_eq!(sigs, [(3, 4, 100.0), (4, 4, 100.0), (3, 8, 140.0)], "{ext}");
        assert_eq!(p.notes.len(), 8, "{ext}: the tied note is one note");
        assert!(p.notes.iter().any(|n| n.technique == Some(Technique::Bend) && n.link_to.is_some()), "{ext}");
        assert!(p.notes.iter().any(|n| matches!(n.technique, Some(Technique::Slide | Technique::ShiftSlide)) && n.link_to.is_some()), "{ext}");
        assert!(p.notes.iter().any(|n| n.legato.is_some()) && p.notes.iter().any(|n| n.vibrato), "{ext}");
        assert_eq!(p.notes.iter().any(|n| n.technique == Some(Technique::PalmMute)), ext != "gp3", "{ext}");
    }
}

fn imported(opts: &ImportOptions) -> fretscribe_import::Import {
    let b = export_gp5(&rich(), &export_opts()).unwrap().bytes;
    import(&b, Format::Gp, opts).unwrap()
}

/// A project with audio-length grid at 100 bpm and two notes in its first measure.
fn target() -> Project {
    let mut p = Project::new(Track::new(1, "Mine", TrackRole::Guitar), 30.0, 100.0, TimeSignature::COMMON);
    put(&mut p, 1, 40, Some((0, 0)), 0, 0.0, 1.0);
    put(&mut p, 2, 45, Some((1, 0)), 0, 1.0, 2.0);
    p
}

fn ids_are_sound(p: &Project) {
    p.validate().unwrap();
    let ids: std::collections::HashSet<_> = p.notes.iter().map(|n| n.id).collect();
    assert_eq!(ids.len(), p.notes.len());
    for n in &p.notes {
        assert!(n.link_to.is_none_or(|t| ids.contains(&t)) && n.legato.is_none_or(|l| ids.contains(&l.from)) && n.grace_of.is_none_or(|g| ids.contains(&g.main)));
        assert!(p.measures.iter().any(|m| m.id == n.start.measure) && p.measures.iter().any(|m| m.id == n.end.measure));
    }
}

#[test]
fn replace_drops_the_notes_and_follows_the_file() {
    let imp = imported(&ImportOptions::default());
    let mut p = target();
    fretscribe_import::place(&mut p, &imp.project, fretscribe_import::Merge::Replace, true);
    ids_are_sound(&p);
    assert_eq!(p.notes.len(), imp.project.notes.len());
    assert_eq!((p.tuning.open_strings.clone(), p.capo), (imp.project.tuning.open_strings.clone(), 2));
    assert_eq!((p.measures[2].time_sig, p.measures[2].tempo_bpm), (TimeSignature::new(3, 4), 90.0));
    assert!(p.measures.len() >= imp.project.measures.len());
}

#[test]
fn replace_without_the_tempo_keeps_the_project_tempos() {
    let imp = imported(&ImportOptions { tempo: false, ..ImportOptions::default() });
    let mut p = target();
    fretscribe_import::place(&mut p, &imp.project, fretscribe_import::Merge::Replace, false);
    assert!(p.measures.iter().all(|m| m.tempo_bpm == 100.0));
    ids_are_sound(&p);
}

#[test]
fn append_goes_after_the_last_note_and_keeps_the_rest() {
    let mut p = target();
    let before = p.notes.clone();
    assert_eq!(fretscribe_import::first_free(&p), 1);
    let onto = p.measures.iter().skip(1).map(|m| m.time_sig).collect();
    let imp = imported(&ImportOptions { bars: Bars::Truncate, onto, tuning: Some((p.tuning.open_strings.clone(), p.capo)), ..ImportOptions::default() });
    fretscribe_import::place(&mut p, &imp.project, fretscribe_import::Merge::Append, false);
    ids_are_sound(&p);
    assert_eq!(&p.notes[..2], &before[..]);
    let first = p.measures[1].id;
    let index = |id| p.measures.iter().position(|m| m.id == id).unwrap();
    assert!(p.notes[2..].iter().all(|n| index(n.start.measure) >= index(first)));
    assert_eq!(p.notes.len(), 2 + imp.project.notes.len());
    assert!(p.measures.iter().all(|m| m.time_sig == TimeSignature::COMMON && m.tempo_bpm == 100.0), "the project's grid stays");
    assert_eq!(p.tuning.open_strings, vec![40, 45, 50, 55, 59, 64], "the project keeps its tuning");
}

#[test]
fn notes_are_placed_on_the_project_tuning() {
    let standard = vec![40, 45, 50, 55, 59, 64];
    let imp = imported(&ImportOptions { tuning: Some((standard.clone(), 0)), ..ImportOptions::default() });
    assert_eq!((imp.project.tuning.open_strings.clone(), imp.project.capo), (standard, 0));
    let plain = imported(&ImportOptions::default());
    let pitches = |p: &Project| p.notes.iter().map(|n| n.midi).collect::<Vec<_>>();
    assert_eq!(pitches(&imp.project), pitches(&plain.project), "pitches do not change");
    for n in &imp.project.notes {
        let (s, f) = n.string_fret.unwrap();
        if matches!(n.technique, Some(Technique::Harmonic | Technique::PinchHarmonic)) {
            continue;
        }
        let written = imp.project.tuning.open_strings[s as usize] + f;
        let bent = n.technique == Some(Technique::Bend) || imp.project.notes.iter().any(|o| o.link_to == Some(n.id) && o.technique == Some(Technique::Bend));
        assert!(if bent { (written..=written + 4).contains(&n.midi) } else { written == n.midi }, "{n:?}");
    }
}

#[test]
fn bars_follow_the_signatures_of_the_project_when_they_do_not_match_the_file() {
    let file = export_musicxml(&rich(), &export_opts()).bytes;
    let three = vec![TimeSignature::new(3, 4)];
    let cut = import(&file, Format::MusicXml, &ImportOptions { bars: Bars::Truncate, onto: three.clone(), ..ImportOptions::default() }).unwrap();
    assert!(cut.project.measures.iter().all(|m| m.time_sig == three[0]));
    assert!(cut.warnings.iter().any(|w| w.contains("cut or dropped")), "{:?}", cut.warnings);
    let over = import(&file, Format::MusicXml, &ImportOptions { bars: Bars::Overflow, onto: three, ..ImportOptions::default() }).unwrap();
    assert!(over.project.measures.iter().all(|m| m.time_sig == TimeSignature::new(3, 4)));
    assert!(!over.project.notes.is_empty());
}

#[test]
fn an_imported_project_lays_out_into_whole_bars() {
    let opts = ImportOptions::default();
    let from_gp = import(&export_gp5(&rich(), &export_opts()).unwrap().bytes, Format::Gp, &opts).unwrap().project;
    let from_xml = import(&export_musicxml(&rich(), &export_opts()).bytes, Format::MusicXml, &opts).unwrap().project;
    for p in [from_gp, from_xml] {
        let layout = fretscribe_notation::staff::layout(&p.notes, &p.measures, &Default::default());
        for (i, m) in p.measures.iter().enumerate().filter(|(i, _)| layout.measures[*i].has_content) {
            let sum: f64 = layout.events.iter().filter(|e| e.measure == i).map(|e| e.duration_beats).sum();
            assert!((sum - m.time_sig.beats()).abs() < 1e-6, "measure {i}: {sum} beats of {}", m.time_sig.beats());
        }
    }
}

/// For the real readers (PyGuitarPro, xmllint, TuxGuitar's `GP5InputStream`): `IMPORT_OUT=dir cargo test -- --ignored`.
#[test]
#[ignore]
fn write_reexports() {
    let dir = std::env::var("IMPORT_OUT").expect("IMPORT_OUT");
    let src = export_gp5(&rich(), &export_opts()).unwrap().bytes;
    for (name, format) in [("gp5", Format::Gp), ("xml", Format::MusicXml)] {
        let bytes = if name == "gp5" { src.clone() } else { export_musicxml(&rich(), &export_opts()).bytes };
        let p = import(&bytes, format, &ImportOptions::default()).unwrap().project;
        std::fs::write(format!("{dir}/from_{name}.gp5"), export_gp5(&p, &export_opts()).unwrap().bytes).unwrap();
        std::fs::write(format!("{dir}/from_{name}.musicxml"), export_musicxml(&p, &export_opts()).bytes).unwrap();
    }
}

#[test]
fn a_file_written_like_musescore_does() {
    let b = std::fs::read(format!("{}/fixtures/import/musescore_style.musicxml", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let info = inspect(&b, Format::detect(&b, "musicxml").unwrap()).unwrap();
    assert_eq!((info.title.as_str(), info.tracks.len(), info.tracks[1].name.as_str()), ("Golden", 2, "Guitar"));
    let p = import(&b, Format::MusicXml, &ImportOptions { track: 1, ..ImportOptions::default() }).unwrap().project;
    assert_eq!((p.measures[0].time_sig, p.measures[0].tempo_bpm), (TimeSignature::new(3, 4), 90.0));
    // The octave change of the transposition lowers every sounding pitch; the tied pair is one note; the TAB staff gives string and fret.
    let notes: Vec<_> = p.notes.iter().map(|n| (n.midi, n.string_fret, n.end.tick - n.start.tick)).collect();
    assert!(notes.contains(&(60, Some((4, 1)), 48)) && notes.iter().any(|n| n.0 == 60 && n.2 == 96) && notes.iter().any(|n| n.0 == 64 && n.2 == 48), "{notes:?}");
    assert_eq!(p.notes.len(), 3, "{notes:?}");
}

/// Notes tied with the model's tie link are one note once imported.
fn merge_ties(p: &Project) -> Project {
    let mut p = p.clone();
    while let Some(i) = p.notes.iter().position(|n| n.technique == Some(Technique::Tie) && n.link_to.is_some()) {
        let tail = p.notes.remove(p.notes.iter().position(|t| Some(t.id) == p.notes[i].link_to).unwrap());
        let i = p.notes.iter().position(|n| n.technique == Some(Technique::Tie) && n.link_to == Some(tail.id)).unwrap();
        let head = p.notes[i].id;
        let n = &mut p.notes[i];
        (n.end, n.technique, n.link_to) = (tail.end, tail.technique, tail.link_to);
        n.vibrato |= tail.vibrato;
        for o in &mut p.notes {
            if let Some(l) = o.legato.as_mut().filter(|l| l.from == tail.id) {
                l.from = head;
            }
        }
    }
    p
}

#[test]
fn a_real_project_survives_repeated_round_trips() {
    let p0 = busy();
    for gp in [true, false] {
        let mut cur = merge_ties(&p0);
        for round in 1..=3 {
            let next = if gp {
                import(&export_gp5(&cur, &export_opts()).unwrap().bytes, Format::Gp, &ImportOptions::default())
            } else {
                import(&export_musicxml(&cur, &export_opts()).bytes, Format::MusicXml, &ImportOptions::default())
            }
            .unwrap()
            .project;
            let (a, b) = (rows(&cur, false), rows(&next, false));
            if a.len() != b.len() {
                let miss = |x: &[Row], y: &[Row]| x.iter().filter(|r| !y.contains(r)).take(40).map(|r| format!("{r:?}")).collect::<Vec<_>>();
                eprintln!("only before: {:#?}\nonly after: {:#?}", miss(&a, &b), miss(&b, &a));
            }
            assert_eq!(a.len(), b.len(), "gp={gp} round {round}: note count");
            let bad: Vec<_> = a.iter().zip(&b).enumerate().filter(|(_, (x, y))| x != y).collect();
            for (i, (x, y)) in bad.iter().take(12) {
                eprintln!("gp={gp} round {round} note {i}:\n  {x:?}\n  {y:?}");
            }
            assert!(bad.is_empty(), "gp={gp} round {round}: {} notes differ", bad.len());
            cur = next;
        }
    }
}

#[test]
fn a_bend_over_a_long_note_and_two_bends_in_a_row_survive_gp5() {
    let mut p = base(10.0);
    // A two-semitone bend over two beats, then a whole-tone bend straight into another.
    put(&mut p, 1, 60, Some((4, 1)), 0, 0.0, 2.0);
    last(&mut p).technique = Some(Technique::Bend);
    last(&mut p).link_to = Some(2);
    put(&mut p, 2, 62, Some((4, 1)), 0, 2.0, 3.0);
    last(&mut p).technique = Some(Technique::Bend);
    last(&mut p).link_to = Some(3);
    put(&mut p, 3, 64, Some((4, 1)), 0, 3.0, 4.0);
    let back = import(&export_gp5(&p, &export_opts()).unwrap().bytes, Format::Gp, &ImportOptions::default()).unwrap().project;
    let key = |p: &Project| p.notes.iter().map(|n| (n.midi, n.start, n.technique)).collect::<Vec<_>>();
    assert_eq!(key(&back), key(&p));
}

#[test]
fn a_bend_a_tie_leads_into_is_one_chain_in_gp5() {
    let mut p = base(10.0);
    for (id, midi, from) in [(1, 60, 0.0), (2, 61, 1.0), (3, 61, 2.0), (4, 60, 3.0)] {
        put(&mut p, id, midi, Some((4, 1)), 0, from, from + 1.0);
    }
    for (a, b) in [(0, 1), (2, 3)] {
        p.notes[a].technique = Some(Technique::Bend);
        p.notes[a].link_to = Some(b as u64 + 1);
    }
    p.notes[1].technique = Some(Technique::Tie);
    p.notes[1].link_to = Some(3);
    let bytes = export_gp5(&p, &export_opts()).unwrap().bytes;
    let mut song = guitarpro::Song::default();
    song.read_gp5(&bytes).unwrap();
    let kinds: Vec<_> = song.tracks[0].measures[0].voices[0].beats.iter().filter(|b| !b.notes.is_empty()).map(|b| b.notes[0].kind.clone()).collect();
    assert_eq!(kinds, [guitarpro::NoteType::Normal, guitarpro::NoteType::Tie, guitarpro::NoteType::Tie, guitarpro::NoteType::Tie]);
    let back = import(&bytes, Format::Gp, &ImportOptions::default()).unwrap().project;
    let key = |p: &Project| p.notes.iter().map(|n| (n.midi, n.start, n.technique, n.link_to)).collect::<Vec<_>>();
    assert_eq!(key(&back), key(&p));
}

/// Chords of 2, 3 and 6 notes with brush strokes, one of them long enough to be split by a tie.
fn stroked(kinds: [(GraceKind, bool); 4]) -> Project {
    let mut p = base(20.0);
    let chords: [(&[u8], f64, f64); 4] = [(&[40, 45], 0.0, 1.0), (&[40, 45, 50], 1.0, 2.0), (&[40, 45, 50, 55, 59, 64], 2.0, 3.0), (&[45, 50, 55], 3.0, 4.0)];
    let mut id = 1;
    let mut groups = Vec::new();
    for (notes, from, to) in chords {
        let mut ids = Vec::new();
        for (k, &m) in notes.iter().enumerate() {
            let sf = [(0, 0), (1, 0), (2, 0), (3, 0), (4, 0), (5, 0)][if notes[0] == 45 { k + 1 } else { k }];
            put(&mut p, id, m, Some(sf), 0, from, to);
            ids.push(id);
            id += 1;
        }
        groups.push(ids);
    }
    // The last chord is held long enough to be split into tied pieces.
    for n in p.notes.iter_mut().filter(|n| groups[3].contains(&n.id)) {
        n.end = TimePos::at(p.measures[1].id, 1.5);
    }
    for (ids, (kind, on_beat)) in groups.iter().zip(kinds) {
        p.stroke_selection(ids, Some(kind)).unwrap();
        if !on_beat {
            p.flip_stroke_timing(ids[0]).unwrap();
        }
    }
    p
}

/// `(chord onset ticks, notes, direction)` of each stroke.
fn strokes(p: &Project) -> Vec<(i64, usize, GraceKind)> {
    let map = fretscribe_core::TempoMap::new(&p.measures);
    let mut mains: Vec<u64> = p.notes.iter().filter_map(|n| n.stroke().map(|g| g.main)).collect();
    mains.sort_unstable();
    mains.dedup();
    let mut out: Vec<_> = mains
        .into_iter()
        .map(|m| {
            let g = p.stroke_group(m).unwrap();
            (map.pos_to_ticks(p.chord_onset(m).unwrap()).unwrap(), g.len(), p.note(g[0]).unwrap().stroke().unwrap().kind)
        })
        .collect();
    out.sort_by_key(|s| s.0);
    out
}

#[test]
fn brush_strokes_round_trip_through_musicxml_with_their_notated_onset() {
    use GraceKind::{StrokeDown as D, StrokeUp as U};
    let p = stroked([(D, true), (U, false), (D, false), (U, true)]);
    let x = export_musicxml(&p, &export_opts()).bytes;
    assert!(String::from_utf8_lossy(&x).contains("<arpeggiate direction=\"up\"/>"));
    let back = import(&x, Format::MusicXml, &ImportOptions::default()).unwrap();
    assert_eq!(strokes(&back.project), strokes(&p));
    assert!(back.project.validate().is_ok());
    // Every stroke note of the original is a stroke note again, starting on the beat.
    assert!(back.project.notes.iter().filter_map(|n| n.stroke()).all(|g| g.on_beat));
}

#[test]
fn brush_strokes_round_trip_through_gp5_losing_speed_and_timing() {
    use GraceKind::{StrokeDown as D, StrokeUp as U};
    let p = stroked([(D, true), (U, true), (D, false), (U, true)]);
    let e = export_gp5(&p, &export_opts()).unwrap();
    assert!(e.warnings.iter().any(|w| w.contains("end on the beat")));
    let back = import(&e.bytes, Format::Gp, &ImportOptions::default()).unwrap();
    assert_eq!(strokes(&back.project), strokes(&p));
    assert!(back.warnings.iter().any(|w| w.contains("Brush strokes start on the beat")));
    assert!(back.project.notes.iter().filter_map(|n| n.stroke()).all(|g| g.on_beat));
}

/// Two ties of one pitch are open when a continuation without a string arrives: the same one takes it every time.
#[test]
fn a_tie_without_a_string_is_deterministic() {
    let note = |tie: &str, string: &str| {
        format!("<note><pitch><step>E</step><octave>4</octave></pitch><duration>1</duration><tie type=\"{tie}\"/><notations><technical>{string}</technical></notations></note>")
    };
    let xml = format!(
        "<score-partwise><part-list><score-part id=\"P1\"><part-name>G</part-name></score-part></part-list><part id=\"P1\"><measure number=\"1\"><attributes><divisions>1</divisions></attributes>{}{}{}</measure></part></score-partwise>",
        note("start", "<string>2</string><fret>5</fret>"),
        note("start", "<string>3</string><fret>9</fret>"),
        note("stop", ""),
    );
    let notes = || {
        let p = import(xml.as_bytes(), Format::MusicXml, &ImportOptions::default()).unwrap().project;
        p.notes.iter().map(|n| (n.string_fret, n.start, n.end)).collect::<Vec<_>>()
    };
    let first = notes();
    assert!((0..40).all(|_| notes() == first), "{first:?}");
}

#[test]
fn chord_names_round_trip_through_guitar_pro() {
    let p = rich();
    let at = |m: usize, sec: f64| (p.measures[m].start_sec + sec, m);
    let names = [(at(0, 0.0).0, "C".to_owned()), (at(1, 0.0).0, "F\u{266f}m7/E whatever".to_owned())];
    let o = ExportOptions { chords: true, chord_names: names.to_vec(), ..export_opts() };
    let g = export_gp5(&p, &o).unwrap().bytes;
    let back = import(&g, Format::Gp, &ImportOptions::default()).unwrap();
    check(&back, &p, true);
    let got = &back.project.harmony.chord_edits;
    assert_eq!(got.iter().map(|c| c.1.as_str()).collect::<Vec<_>>(), ["C", "F#m7/E whatever"]);
    assert!((got[1].0 - back.project.measures[1].start_sec).abs() < 1e-6);
    // Placed in a project, a name holds on every beat until the next one.
    let mut into = base(20.0);
    fretscribe_import::place(&mut into, &back.project, fretscribe_import::Merge::Replace, true);
    let beats = |m: usize| into.harmony.chord_edit((into.measures[m].start_sec, into.measures[m].start_sec + 0.4)).map(str::to_owned);
    assert_eq!((beats(0).as_deref(), beats(1).as_deref(), beats(2).as_deref()), (Some("C"), Some("F#m7/E whatever"), Some("F#m7/E whatever")));
    let off = ImportOptions { chords: false, ..ImportOptions::default() };
    assert!(import(&g, Format::Gp, &off).unwrap().project.harmony.chord_edits.is_empty());
}

/// Two measures of notes, repeated; `shape` edits the section further.
fn repeated(plays: u8, shape: impl Fn(&mut Project)) -> Project {
    let mut p = base(16.0);
    for (i, midi) in [52_u8, 54].into_iter().enumerate() {
        put(&mut p, 1 + i as u64, midi, Some((1, midi - 45)), i, 0.0, 1.0);
    }
    p.set_repeat_start(0, true).unwrap();
    p.set_repeat_end(1, Some(plays), None).unwrap();
    shape(&mut p);
    p
}

/// What each measure is: its source (display number), its pass, and the notes the expanded project plays in it.
fn shape_of(p: &Project, len: usize) -> Vec<(usize, u8, Vec<u8>)> {
    let e = fretscribe_core::repeat::expand(p).project;
    (0..len).map(|i| (p.display_number(i), p.measures[i].repeat_pass, e.notes.iter().filter(|n| n.start.measure == e.measures[i].id).map(|n| n.midi).collect())).collect()
}

fn repeat_round_trip(p: &Project) {
    let opts = ExportOptions { trim_trailing: true, ..export_opts() };
    for back in [(export_musicxml(p, &opts).bytes, Format::MusicXml), (export_gp5(p, &opts).unwrap().bytes, Format::Gp), (export_gp(p, &opts).unwrap().bytes, Format::Gp)]
        .map(|(bytes, format)| import(&bytes, format, &ImportOptions::default()).unwrap())
    {
        assert!(back.warnings.is_empty(), "{:?}", back.warnings);
        let len = back.project.measures.len();
        assert_eq!(shape_of(&back.project, len), shape_of(p, len));
        assert_eq!(back.project.measures.iter().filter(|m| m.repeat_of.is_some()).count(), p.measures[..len].iter().filter(|m| m.repeat_of.is_some()).count());
        assert!(back.project.notes.iter().all(|n| back.project.measures.iter().any(|m| m.id == n.start.measure && m.repeat_of.is_none())));
    }
}

#[test]
fn a_single_repeat_and_three_plays_round_trip() {
    repeat_round_trip(&repeated(2, |_| {}));
    repeat_round_trip(&repeated(3, |_| {}));
}

#[test]
fn an_ending_on_the_first_pass_round_trips() {
    repeat_round_trip(&repeated(2, |p| {
        p.add_ending(1, fretscribe_core::repeat::Side::After, None).unwrap();
        put(p, 9, 59, Some((1, 14)), 2, 0.0, 1.0);
    }));
}

#[test]
fn endings_over_many_plays_round_trip() {
    // Four plays: one measure on passes 1-3, and one only on pass 4 written ahead of a common one.
    let p = repeated(4, |p| {
        p.set_pass(0, 4, false, None).unwrap();
        let last = |p: &Project| p.measures.iter().rposition(|m| m.repeat_pass == 4).unwrap();
        p.add_ending(last(p), fretscribe_core::repeat::Side::Before, None).unwrap();
        put(p, 9, 59, Some((1, 14)), last(p) - 1, 0.0, 1.0);
    });
    assert!(fretscribe_core::repeat::compact(&p.measures, p.measures.len()).iter().all(|w| p.measures[w.index].repeat_of.is_none()));
    repeat_round_trip(&p);
}

#[test]
fn an_extra_measure_on_the_second_pass_round_trips() {
    repeat_round_trip(&repeated(2, |p| {
        p.set_pass(1, 2, false, None).unwrap();
        put(p, 9, 59, Some((1, 14)), 3, 0.0, 1.0);
    }));
}

#[test]
fn two_sections_in_a_row_round_trip() {
    repeat_round_trip(&repeated(2, |p| {
        put(p, 9, 57, Some((1, 12)), 4, 0.0, 1.0);
        p.set_repeat_start(4, true).unwrap();
        p.set_repeat_end(4, Some(2), None).unwrap();
    }));
}

#[test]
fn unfollowed_shapes_are_kept_once_with_a_warning() {
    // Nested repeat bars in a MusicXML file.
    let x = r#"<?xml version="1.0"?><score-partwise><part-list><score-part id="P1"><part-name>G</part-name></score-part></part-list><part id="P1">
<measure number="1"><barline location="left"><repeat direction="forward"/></barline></measure>
<measure number="2"><barline location="left"><repeat direction="forward"/></barline></measure>
<measure number="3"><barline location="right"><repeat direction="backward"/></barline></measure></part></score-partwise>"#;
    let back = import(x.as_bytes(), Format::MusicXml, &ImportOptions::default()).unwrap();
    assert_eq!(back.warnings.len(), 1, "{:?}", back.warnings);
    assert!(back.project.measures.iter().all(|m| m.repeat_of.is_none()));
}

#[test]
fn placing_an_import_carries_its_repeats() {
    let p = repeated(2, |_| {});
    let back = import(&export_musicxml(&p, &export_opts()).bytes, Format::MusicXml, &ImportOptions::default()).unwrap();
    let mut target = target();
    fretscribe_import::place(&mut target, &back.project, fretscribe_import::Merge::Replace, true);
    assert!(target.validate().is_ok());
    assert_eq!(target.measures.iter().filter(|m| m.repeat_of.is_some()).count(), 2);
    assert_eq!(target.display_number(2), 1);
}

/// Two slides: a legato one (the second note is not picked again) and a shift one.
fn slides() -> Project {
    let mut p = base(10.0);
    for (id, midi, fret, m) in [(1, 52, 7, 0), (2, 54, 9, 0), (3, 55, 10, 1), (4, 57, 12, 1)] {
        let (from, to) = ((id as f64 - 1.0) % 2.0 * 2.0, (id as f64 - 1.0) % 2.0 * 2.0 + 2.0);
        put(&mut p, id, midi, Some((1, fret)), m, from, to);
    }
    p.link_notes(1, 2, LinkType::Slide).unwrap();
    p.link_notes(3, 4, LinkType::ShiftSlide).unwrap();
    p
}

#[test]
fn legato_and_shift_slides_are_told_apart_in_every_format() {
    let p = slides();
    let kinds = |p: &Project| p.notes.iter().filter(|n| n.link_to.is_some()).map(|n| n.technique).collect::<Vec<_>>();
    let want = vec![Some(Technique::Slide), Some(Technique::ShiftSlide)];
    let x = export_musicxml(&p, &export_opts()).bytes;
    assert_eq!(String::from_utf8_lossy(&x).matches("<slur type=\"start\"/>").count(), 1);
    assert_eq!(kinds(&import(&x, Format::MusicXml, &ImportOptions::default()).unwrap().project), want);
    let g = export_gp5(&p, &export_opts()).unwrap().bytes;
    assert_eq!(kinds(&import(&g, Format::Gp, &ImportOptions::default()).unwrap().project), want);
    let gpif = gpif_of(&p).0;
    assert_eq!((gpif.matches("<Flags>2</Flags>").count(), gpif.matches("<Flags>1</Flags>").count()), (1, 1));
}

/// Dead notes joined by slides: in from below/above and out upwards/downwards, and a ghost note that slides like any other.
#[test]
fn dead_notes_become_slide_in_and_out_marks_and_are_not_written() {
    let mut p = base(10.0);
    for (id, midi, sf, m, from) in [(1, 48, (1, 3), 0, 0.0), (2, 55, (3, 0), 0, 1.0), (3, 60, (3, 5), 0, 2.0), (4, 62, (3, 7), 1, 0.0), (5, 55, (3, 0), 1, 1.0), (6, 40, (0, 0), 1, 2.0)] {
        put(&mut p, id, midi, Some(sf), m, from, from + 1.0);
    }
    for id in [1, 3, 4, 6] {
        p.notes.iter_mut().find(|n| n.id == id).unwrap().technique = Some(Technique::Dead);
    }
    p.notes[4].ghost = true;
    for (a, b) in [(1, 2), (2, 3), (4, 5), (5, 6)] {
        p.link_notes(a, b, LinkType::Slide).unwrap();
    }
    let x = String::from_utf8(export_musicxml(&p, &export_opts()).bytes).unwrap();
    assert_eq!(x.matches("<pitch>").count(), 2, "{x}");
    for tag in ["scoop", "doit", "plop", "falloff"] {
        assert_eq!(x.matches(&format!("<{tag}/>")).count(), 1, "{tag}");
    }
    let g = export_gp5(&p, &export_opts()).unwrap();
    assert_eq!(import(&g.bytes, Format::Gp, &ImportOptions::default()).unwrap().project.notes.len(), 2);
    let (gpif, warnings) = gpif_of(&p);
    assert!(warnings.is_empty(), "{warnings:?}");
    for flags in [8 + 16, 4 + 32] {
        assert_eq!(gpif.matches(&format!("<Flags>{flags}</Flags>")).count(), 1, "{flags}");
    }
}

fn gpif_of(p: &Project) -> (String, Vec<String>) {
    let e = export_gp(p, &export_opts()).unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(e.bytes)).unwrap();
    let mut gpif = String::new();
    std::io::Read::read_to_string(&mut z.by_name("Content/score.gpif").unwrap(), &mut gpif).unwrap();
    (gpif, e.warnings)
}

#[test]
fn tap_slap_and_pop_round_trip_through_musicxml_and_gp5_and_and_are_written_to_gp() {
    let mut p = base(10.0);
    for (id, techniques) in [(1, Technique::Tap), (2, Technique::Slap), (3, Technique::Pop)] {
        put(&mut p, id, 40 + id as u8, Some((0, id as u8)), 0, id as f64 - 1.0, id as f64);
        last(&mut p).technique = Some(techniques);
    }
    let want = vec![Some(Technique::Tap), Some(Technique::Slap), Some(Technique::Pop)];
    let techniques = |p: &Project| p.notes.iter().map(|n| n.technique).collect::<Vec<_>>();
    let x = export_musicxml(&p, &export_opts()).bytes;
    let text = String::from_utf8_lossy(&x);
    assert!(text.contains("<tap/>") && text.contains("<other-technical>slap</other-technical>") && text.contains("<other-technical>pop</other-technical>"));
    assert_eq!(techniques(&import(&x, Format::MusicXml, &ImportOptions::default()).unwrap().project), want);
    let g = export_gp5(&p, &export_opts()).unwrap().bytes;
    assert_eq!(techniques(&import(&g, Format::Gp, &ImportOptions::default()).unwrap().project), want);
    let (gpif, warnings) = gpif_of(&p);
    assert!(warnings.is_empty(), "{warnings:?}");
    for name in ["Tapped", "Slapped", "Popped"] {
        assert_eq!(gpif.matches(&format!("<Property name=\"{name}\"><Enable />")).count(), 1, "{name}");
    }
}

#[test]
fn a_brushed_chord_with_a_hammer_on_keeps_both_in_every_format() {
    let mut p = base(10.0);
    for (id, midi, sf, from) in [(1, 40, (0, 0), 0.0), (2, 45, (1, 0), 0.0), (3, 50, (2, 0), 0.0), (4, 52, (2, 2), 2.0)] {
        put(&mut p, id, midi, Some(sf), 0, from, from + 2.0);
    }
    p.stroke_selection(&[1, 2, 3], None).unwrap();
    p.force_legato(3, 4).unwrap();
    let seen = |p: &Project| (p.notes.iter().filter(|n| n.stroke().is_some()).count(), p.notes.iter().filter(|n| n.legato.is_some()).count());
    assert_eq!(seen(&p), (2, 1));
    assert_eq!(seen(&import(&export_musicxml(&p, &export_opts()).bytes, Format::MusicXml, &ImportOptions::default()).unwrap().project), (2, 1));
    assert_eq!(seen(&import(&export_gp5(&p, &export_opts()).unwrap().bytes, Format::Gp, &ImportOptions::default()).unwrap().project), (2, 1));
    let gp = export_gp(&p, &export_opts()).unwrap();
    assert!(!gp.warnings.iter().any(|w| w.to_lowercase().contains("stroke") && !w.contains("end on the beat")), "{:?}", gp.warnings);
}

#[test]
fn a_bend_and_its_landing_note_are_one_beat_whose_offset_follows_their_lengths() {
    let mut p = base(20.0);
    put(&mut p, 1, 46, Some((2, 6)), 0, 0.0, 0.25);
    last(&mut p).technique = Some(Technique::Bend);
    last(&mut p).link_to = Some(2);
    put(&mut p, 2, 48, Some((2, 8)), 0, 0.25, 0.5);
    let (gpif, _) = gpif_of(&p);
    assert_eq!(gpif.matches("<Property name=\"Bended\">").count(), 1);
    assert!(gpif.contains("<Property name=\"BendDestinationOffset\"><Float>50</Float>"), "{gpif}");
    assert!(gpif.contains("<Property name=\"BendDestinationValue\"><Float>100</Float>"));
    let l = fretscribe_notation::staff::layout(&p.notes, &p.measures, &Default::default());
    assert_eq!(l.events.iter().filter(|e| !e.rest).count(), 1);
    assert_eq!(l.bends[&1].semis, 2);
}
