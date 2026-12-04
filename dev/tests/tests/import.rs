//! Import: round trip through both formats, golden files, robustness (public API only).

use fretscribe_core::{
    set_tempo_scoped, set_time_sig_scoped, GraceKind, GraceNote, Legato, LegatoLink, Note, Project, Propagation, Technique, TimePos, TimeSignature,
    Track, TrackRole, TICKS_PER_BEAT,
};
use fretscribe_export::{export_gp5, export_musicxml, ExportOptions};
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
    last(&mut p).grace_of = Some(GraceNote { main: 9, kind: GraceKind::Acciaccatura });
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
    // Pre-bend: starts bent, releases to the written note.
    put(&mut p, 14, 62, Some((2, 12)), 3, 0.0, 2.0);
    last(&mut p).technique = Some(Technique::Bend);
    last(&mut p).link_to = Some(15);
    put(&mut p, 15, 60, Some((2, 10)), 3, 2.0, 4.0);
    // Pull-off, grace on the beat, natural harmonic, palm mute.
    put(&mut p, 16, 62, Some((3, 7)), 4, 0.0, 1.0);
    put(&mut p, 17, 60, Some((3, 5)), 4, 1.0, 2.0);
    last(&mut p).legato = Some(LegatoLink { kind: Legato::PullOff, from: 16 });
    put(&mut p, 18, 64, Some((4, 5)), 4, 2.0, 4.0);
    put(&mut p, 19, 66, Some((4, 7)), 4, 2.0, 2.25);
    last(&mut p).grace_of = Some(GraceNote { main: 18, kind: GraceKind::Appoggiatura });
    put(&mut p, 20, 64, Some((2, 14)), 5, 0.0, 2.0);
    last(&mut p).technique = Some(Technique::Harmonic);
    put(&mut p, 21, 57, Some((3, 2)), 5, 2.0, 4.0);
    last(&mut p).technique = Some(Technique::PalmMute);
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
    link_at: Option<i64>,
    legato: Option<(Legato, i64)>,
    grace: Option<(GraceKind, i64)>,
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
    let mut out: Vec<Row> = p
        .notes
        .iter()
        .map(|n| {
            let bend_chain = n.technique == Some(Technique::Bend) || p.notes.iter().any(|o| o.link_to == Some(n.id) && o.technique == Some(Technique::Bend));
            Row {
                midi: n.midi,
                sf: n.string_fret,
                span: (n.grace_of.is_none() && (bend_times || !bend_chain)).then(|| (abs(n.start), abs(n.end))),
                tech: n.technique,
                vibrato: n.vibrato,
                link_at: n.link_to.map(start_of),
                legato: n.legato.map(|l| (l.kind, start_of(l.from))),
                grace: n.grace_of.map(|g| (g.kind, start_of(g.main))),
            }
        })
        .collect();
    out.sort_by_key(|r| (r.span.map_or(i64::MAX, |s| s.0), r.midi, r.grace.is_some()));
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
    assert_eq!((back.title.as_str(), back.artist.as_str()), ("Round", "Trip"));
    assert!(back.project.notes.iter().all(|n| n.string_fret.is_some()));
    let (mut a, mut b) = (rows(original, bend_times), rows(&back.project, bend_times));
    if bend_times {
        // Guitar Pro keeps a grace note's fret only: it is played on the string of its main note.
        for r in a.iter_mut().chain(b.iter_mut()).filter(|r| r.grace.is_some()) {
            (r.midi, r.sf) = (0, None);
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
        assert!(p.notes.iter().any(|n| n.technique == Some(Technique::Slide) && n.link_to.is_some()), "{ext}");
        assert!(p.notes.iter().any(|n| n.legato.is_some()) && p.notes.iter().any(|n| n.vibrato), "{ext}");
        assert_eq!(p.notes.iter().any(|n| n.technique == Some(Technique::PalmMute)), ext != "gp3", "{ext}");
    }
}
