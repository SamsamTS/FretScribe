//! MusicXML (partwise, plain or compressed `.mxl`) through `roxmltree`: one part becomes a `Score`.

use std::collections::HashSet;
use std::io::Read;

use fretscribe_core::{TimeSignature, Tuning};
use fretscribe_notation::staff::Base;
use fretscribe_notation::tab::{file_string, BEND_POSITIONS};
use roxmltree::{Document, Node, ParsingOptions};

use crate::score::{Bar, Grace, Piece, Score, Warnings, MAX_MEASURES};
use crate::{ImportError, Info, TrackInfo};

const MAX_NODES: u32 = 5_000_000;
const MAX_UNZIPPED: u64 = 256 << 20;
/// Ticks per quarter note, as the model counts.
const TICKS: f64 = fretscribe_core::TICKS_PER_BEAT as f64;

fn invalid(e: impl ToString) -> ImportError {
    ImportError(e.to_string())
}

fn unzip(bytes: &[u8]) -> Result<String, ImportError> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(invalid)?;
    let mut name = None;
    if let Ok(mut c) = zip.by_name("META-INF/container.xml") {
        let mut text = String::new();
        c.by_ref().take(1 << 20).read_to_string(&mut text).map_err(invalid)?;
        let doc = Document::parse(&text).map_err(invalid)?;
        name = doc.descendants().find(|n| n.has_tag_name("rootfile")).and_then(|n| n.attribute("full-path")).map(str::to_owned);
    }
    let name = name
        .or_else(|| {
            (0..zip.len())
                .filter_map(|i| zip.by_index(i).ok().and_then(|f| f.name().ok().map(|n| n.into_owned())))
                .find(|n| !n.starts_with("META-INF") && (n.ends_with(".xml") || n.ends_with(".musicxml")))
        })
        .ok_or_else(|| ImportError("No score in the archive".into()))?;
    let mut text = String::new();
    zip.by_name(&name).map_err(invalid)?.take(MAX_UNZIPPED).read_to_string(&mut text).map_err(invalid)?;
    Ok(text)
}

fn with_doc<T>(bytes: &[u8], f: impl FnOnce(&Document) -> Result<T, ImportError>) -> Result<T, ImportError> {
    let text = if bytes.starts_with(b"PK") { unzip(bytes)? } else { String::from_utf8_lossy(bytes).into_owned() };
    let doc = Document::parse_with_options(text.trim_start_matches('\u{feff}'), ParsingOptions { allow_dtd: true, nodes_limit: MAX_NODES }).map_err(invalid)?;
    match doc.root_element().tag_name().name() {
        "score-partwise" => f(&doc),
        "score-timewise" => Err(ImportError("Timewise MusicXML files are not supported (save the score as partwise)".into())),
        _ => Err(ImportError("Not a MusicXML score".into())),
    }
}

fn child<'a>(n: Node<'a, 'a>, name: &str) -> Option<Node<'a, 'a>> {
    n.children().find(|c| c.has_tag_name(name))
}

fn txt<'a>(n: Node<'a, 'a>, name: &str) -> Option<&'a str> {
    child(n, name)?.text().map(str::trim)
}

fn num(n: Node, name: &str) -> Option<f64> {
    txt(n, name)?.parse().ok()
}

fn midi_of(step: &str, alter: f64, octave: i32) -> i32 {
    let base = match step {
        "C" => 0,
        "D" => 2,
        "E" => 4,
        "F" => 5,
        "G" => 7,
        "A" => 9,
        _ => 11,
    };
    12 * (octave + 1) + base + alter.round() as i32
}

fn pitch_of(n: Node, prefix: &str) -> Option<i32> {
    let (step, octave) = (txt(n, &format!("{prefix}step"))?, num(n, &format!("{prefix}octave"))?);
    Some(midi_of(step, num(n, &format!("{prefix}alter")).unwrap_or(0.0), octave as i32))
}

/// `(tuning lowest first, capo)` of the first staff that declares one.
fn staff_details(part: Node) -> Option<(Vec<u8>, u8)> {
    let d = part.descendants().find(|n| n.has_tag_name("staff-details") && child(*n, "staff-tuning").is_some())?;
    let mut lines: Vec<(i64, u8)> =
        d.children().filter(|n| n.has_tag_name("staff-tuning")).filter_map(|t| Some((t.attribute("line")?.parse().ok()?, pitch_of(t, "tuning-")?.clamp(0, 127) as u8))).collect();
    lines.sort_by_key(|l| l.0);
    Some((lines.into_iter().map(|l| l.1).collect(), num(d, "capo").unwrap_or(0.0).clamp(0.0, 24.0) as u8))
}

fn parts<'a>(doc: &'a Document) -> Vec<(Node<'a, 'a>, String)> {
    let root = doc.root_element();
    root.children()
        .filter(|n| n.has_tag_name("part"))
        .map(|p| {
            let name = root.descendants().find(|s| s.has_tag_name("score-part") && s.attribute("id") == p.attribute("id")).and_then(|s| txt(s, "part-name")).unwrap_or_default();
            (p, name.to_owned())
        })
        .collect()
}

fn title_artist(doc: &Document) -> (String, String) {
    let root = doc.root_element();
    let title = child(root, "work").and_then(|w| txt(w, "work-title")).or_else(|| txt(root, "movement-title")).unwrap_or_default();
    let ident = child(root, "identification");
    let creators: Vec<Node> = ident.iter().flat_map(|i| i.children().filter(|c| c.has_tag_name("creator"))).collect();
    let artist = creators.iter().find(|c| c.attribute("type") == Some("composer")).or(creators.first()).and_then(|c| c.text()).unwrap_or_default();
    (title.trim().to_owned(), artist.trim().to_owned())
}

pub(crate) fn inspect(bytes: &[u8]) -> Result<Info, ImportError> {
    with_doc(bytes, |doc| {
        let (title, artist) = title_artist(doc);
        let tracks = parts(doc)
            .into_iter()
            .map(|(p, name)| {
                let percussion = p.descendants().any(|n| n.has_tag_name("unpitched")) || p.descendants().any(|n| n.has_tag_name("sign") && n.text().map(str::trim) == Some("percussion"));
                let (tuning, capo) = staff_details(p).unwrap_or_else(|| (Tuning::standard().open_strings, 0));
                TrackInfo { name, strings: tuning.len(), tuning, capo, percussion }
            })
            .collect();
        Ok(Info { title, artist, tracks })
    })
}

struct Raw {
    tab: bool,
    piece: Piece,
}

fn ticks(duration: f64, divisions: f64) -> i64 {
    (duration * TICKS / divisions).round() as i64
}

pub(crate) fn read(bytes: &[u8], index: usize) -> Result<Score, ImportError> {
    with_doc(bytes, |doc| {
        let (part, name) = parts(doc).into_iter().nth(index).ok_or_else(|| ImportError("No such part".into()))?;
        if part.descendants().any(|n| n.has_tag_name("unpitched")) {
            return Err(ImportError("Percussion parts cannot be imported".into()));
        }
        let (tuning, capo) = staff_details(part).unwrap_or_else(|| (Tuning::standard().open_strings, 0));
        let ns = tuning.len();
        let tab_staves: HashSet<u32> =
            part.descendants().filter(|c| c.has_tag_name("clef") && txt(*c, "sign") == Some("TAB")).map(|c| c.attribute("number").and_then(|n| n.parse().ok()).unwrap_or(1)).collect();
        let transpose = part.descendants().find(|n| n.has_tag_name("transpose")).map_or(0, |t| num(t, "chromatic").unwrap_or(0.0) as i32 + 12 * num(t, "octave-change").unwrap_or(0.0) as i32);

        let mut warn = Warnings::default();
        let (mut divisions, mut sig) = (1.0, TimeSignature::COMMON);
        let (mut jumps, mut bad_tab, mut bad_strings) = (0, 0, 0);
        let mut ending = 0_u8;
        let mut bars: Vec<Bar> = Vec::new();
        for m in part.children().filter(|n| n.has_tag_name("measure")) {
            if bars.len() >= MAX_MEASURES {
                return Err(invalid("too many measures"));
            }
            let mut raws: Vec<Raw> = Vec::new();
            let mut pending: Vec<Grace> = Vec::new();
            let (mut cursor, mut last_start, mut max, mut tempo, mut ring) = (0_i64, 0_i64, 0_i64, None::<f64>, false);
            let (mut open, mut close, mut ends) = (false, 0_u8, false);
            for e in m.children().filter(Node::is_element) {
                match e.tag_name().name() {
                    "attributes" => {
                        divisions = num(e, "divisions").filter(|d| *d > 0.0).unwrap_or(divisions);
                        if let Some(t) = child(e, "time") {
                            let beats: u32 = txt(t, "beats").unwrap_or("4").split('+').filter_map(|s| s.trim().parse::<u32>().ok()).sum();
                            let s = TimeSignature::new(beats.min(255) as u8, num(t, "beat-type").unwrap_or(4.0) as u8);
                            sig = if s.is_valid() { s } else { TimeSignature::COMMON };
                        }
                    }
                    "direction" => {
                        for d in e.descendants() {
                            match d.tag_name().name() {
                                "sound" => {
                                    jumps += usize::from(["dacapo", "dalsegno", "tocoda", "fine", "segno", "coda"].iter().any(|a| d.attribute(*a).is_some()));
                                    tempo = tempo.or_else(|| d.attribute("tempo").and_then(|t| t.parse().ok()));
                                }
                                "metronome" if tempo.is_none() => {
                                    let unit = match txt(d, "beat-unit") {
                                        Some("half") => 2.0,
                                        Some("eighth") => 0.5,
                                        Some("16th") => 0.25,
                                        Some("whole") => 4.0,
                                        _ => 1.0,
                                    } * if child(d, "beat-unit-dot").is_some() { 1.5 } else { 1.0 };
                                    tempo = txt(d, "per-minute").and_then(|t| t.split(|c: char| !(c.is_ascii_digit() || c == '.')).next()?.parse::<f64>().ok()).map(|b| b * unit);
                                }
                                "words" => ring |= d.text().is_some_and(|t| t.to_lowercase().contains("let ring")),
                                _ => {}
                            }
                        }
                    }
                    "sound" => {
                        jumps += usize::from(["dacapo", "dalsegno", "tocoda", "fine", "segno", "coda"].iter().any(|a| e.attribute(*a).is_some()));
                        tempo = tempo.or_else(|| e.attribute("tempo").and_then(|t| t.parse().ok()));
                    }
                    "barline" => {
                        if let Some(r) = child(e, "repeat") {
                            match r.attribute("direction") {
                                Some("forward") => open = true,
                                Some("backward") => close = r.attribute("times").and_then(|t| t.parse().ok()).unwrap_or(2),
                                _ => {}
                            }
                        }
                        if let Some(x) = child(e, "ending") {
                            match x.attribute("type") {
                                Some("start") => {
                                    ending =
                                        x.attribute("number").unwrap_or("1").split(',').filter_map(|n| n.trim().parse::<u8>().ok()).filter(|n| (1..=8).contains(n)).fold(0, |m, n| m | 1 << (n - 1))
                                }
                                _ => ends = true,
                            }
                        }
                    }
                    "backup" => cursor -= ticks(num(e, "duration").unwrap_or(0.0), divisions),
                    "forward" => {
                        cursor += ticks(num(e, "duration").unwrap_or(0.0), divisions);
                        max = max.max(cursor);
                    }
                    "note" if child(e, "cue").is_none() => {
                        let dur = ticks(num(e, "duration").unwrap_or(0.0), divisions);
                        let chord = child(e, "chord").is_some();
                        let start = if chord { last_start } else { cursor };
                        let grace = child(e, "grace");
                        if child(e, "rest").is_none() {
                            let written = child(e, "pitch").and_then(|p| pitch_of(p, ""));
                            let Some(written) = written else { continue };
                            let midi = (written + transpose).clamp(0, 127) as u8;
                            let notations: Vec<Node> = e.children().filter(|c| c.has_tag_name("notations")).flat_map(|n| n.descendants()).collect();
                            let of_type = |tag: &str, ty: &str| notations.iter().any(|n| n.has_tag_name(tag) && n.attribute("type") == Some(ty));
                            let mut p = Piece { start, len: dur, midi, ..Piece::default() };
                            p.dead = txt(e, "notehead") == Some("x");
                            p.ghost = child(e, "notehead").is_some_and(|h| h.attribute("parentheses") == Some("yes"));
                            let harmonic = notations.iter().find(|n| n.has_tag_name("harmonic"));
                            p.harmonic = harmonic.map(|h| child(*h, "artificial").is_some());
                            // String and fret, checked against the tuning (a fret counted from the capo is repaired).
                            let sf = notations
                                .iter()
                                .find(|n| n.has_tag_name("string"))
                                .and_then(|s| s.text()?.trim().parse::<usize>().ok())
                                .zip(notations.iter().find(|n| n.has_tag_name("fret")).and_then(|f| f.text()?.trim().parse::<u8>().ok()));
                            p.place = sf.and_then(|(s, f)| {
                                let Some(st) = (1..=ns).contains(&s).then(|| file_string(ns, s)) else {
                                    bad_strings += 1;
                                    return None;
                                };
                                let open = i32::from(tuning[st]);
                                let fix = [0, i32::from(capo)].into_iter().find(|c| harmonic.is_some() || p.dead || open + i32::from(f) + c == i32::from(midi));
                                match fix {
                                    Some(c) => Some((st as u8, f.saturating_add(c as u8))),
                                    None => {
                                        bad_tab += 1;
                                        None
                                    }
                                }
                            });
                            let tie = |ty: &str| e.children().any(|c| c.has_tag_name("tie") && c.attribute("type") == Some(ty)) || of_type("tied", ty);
                            (p.tie_prev, p.tie_next) = (tie("stop"), tie("start"));
                            p.slide_out = of_type("slide", "start").then(|| if of_type("slur", "start") { fretscribe_core::Technique::Slide } else { fretscribe_core::Technique::ShiftSlide });
                            p.legato_out = of_type("hammer-on", "start") || of_type("pull-off", "start");
                            p.vibrato = of_type("wavy-line", "start");
                            p.stroke = notations.iter().find(|n| n.has_tag_name("arpeggiate")).map(|a| a.attribute("direction") == Some("up"));
                            let other = |what: &str| notations.iter().any(|n| n.has_tag_name("other-technical") && n.text().is_some_and(|t| t.to_lowercase().contains(what)));
                            p.palm = other("palm mute") || other("p.m.");
                            p.ring = other("let ring");
                            p.slap = if notations.iter().any(|n| n.has_tag_name("tap")) {
                                Some(fretscribe_core::Technique::Tap)
                            } else if other("slap") {
                                Some(fretscribe_core::Technique::Slap)
                            } else if other("pop") {
                                Some(fretscribe_core::Technique::Pop)
                            } else {
                                None
                            };
                            let mut levels: Vec<f64> = Vec::new();
                            let mut acc = 0.0;
                            for b in notations.iter().filter(|n| n.has_tag_name("bend")) {
                                let alter = num(*b, "bend-alter").unwrap_or(0.0);
                                if child(*b, "pre-bend").is_some() {
                                    acc = alter;
                                } else {
                                    if levels.is_empty() {
                                        levels.push(0.0);
                                    }
                                    acc += if child(*b, "release").is_some() { -alter.abs() } else { alter };
                                }
                                levels.push(acc);
                            }
                            if !levels.is_empty() {
                                let n = levels.len();
                                p.bend = levels.iter().enumerate().map(|(k, l)| (BEND_POSITIONS * k as i64 / n as i64, l.round() as i32)).collect();
                            }
                            if let Some(g) = grace {
                                let early = g.attribute("slash") == Some("yes");
                                let len = txt(e, "type").and_then(Base::from_name).map_or(12, Base::ticks);
                                pending.push(Grace { midi, place: p.place, dead: p.dead, ghost: p.ghost, early, len, legato: p.legato_out, slide: p.slide_out.is_some() });
                                continue;
                            }
                            if dur <= 0 {
                                continue;
                            }
                            p.graces = std::mem::take(&mut pending);
                            let staff: u32 = txt(e, "staff").and_then(|s| s.parse().ok()).unwrap_or(1);
                            raws.push(Raw { tab: tab_staves.contains(&staff), piece: p });
                        }
                        if grace.is_none() {
                            if !chord {
                                last_start = cursor;
                                cursor += dur;
                            }
                            max = max.max(cursor);
                        }
                    }
                    _ => {}
                }
            }
            // The TAB staff only supplies string and fret to the notes of the other staves.
            let main = raws.iter().any(|r| !r.tab);
            let supply: Vec<(i64, u8, (u8, u8))> = raws.iter().filter(|r| r.tab && main).filter_map(|r| Some((r.piece.start, r.piece.midi, r.piece.place?))).collect();
            let pieces: Vec<Piece> = raws
                .into_iter()
                .filter(|r| !r.tab || !main)
                .map(|mut r| {
                    if r.piece.place.is_none() {
                        r.piece.place = supply.iter().find(|s| s.0 == r.piece.start && s.1 == r.piece.midi).map(|s| s.2);
                    }
                    r.piece
                })
                .collect();
            bars.push(Bar { open, close: if close == 1 { 2 } else { close }, ending, sig, tempo, let_ring: ring, len: max, pieces });
            if ends {
                ending = 0;
            }
        }
        warn.add_n("Jumps (D.C., segno, coda) were not followed", jumps);
        warn.add_n("Tab numbers that do not match the tuning were ignored", bad_tab);
        warn.add_n("Tab numbers on strings the tuning does not have were ignored", bad_strings);
        Ok(Score { name, tuning, capo, bars, warn, chords: Vec::new() })
    })
}
