//! Guitar Pro 7 and 8 (`.gp`, a zip around `Content/score.gpif`) through `roxmltree`: one track becomes a `Score`.

use std::collections::HashMap;
use std::io::Read;

use fretscribe_core::{Technique, TimeSignature};
use fretscribe_notation::staff::Duration;
use fretscribe_notation::tab::{node_semitones, BEND_POSITIONS};
use roxmltree::{Document, Node};

use crate::score::{Bar, Grace, Piece, Score, Warnings, MAX_MEASURES};
use crate::{invalid, parse_xml, ImportError, Info, TrackInfo};

const MAX_UNZIPPED: u64 = 256 << 20;
/// A GPIF bend value of 100 is a whole tone.
const BEND_UNIT: f64 = 50.0;

pub(crate) fn is_gp(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK") && zip::ZipArchive::new(std::io::Cursor::new(bytes)).is_ok_and(|mut z| z.by_name("Content/score.gpif").is_ok())
}

fn with_doc<T>(bytes: &[u8], f: impl FnOnce(&Document) -> Result<T, ImportError>) -> Result<T, ImportError> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(invalid)?;
    let mut text = String::new();
    zip.by_name("Content/score.gpif").map_err(|_| ImportError("No score in the archive".into()))?.take(MAX_UNZIPPED).read_to_string(&mut text).map_err(invalid)?;
    let doc = parse_xml(&text)?;
    f(&doc)
}

fn child<'a, 'b>(n: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    n.children().find(|c| c.has_tag_name(name))
}

fn text<'a>(n: Node<'a, '_>, name: &str) -> Option<&'a str> {
    child(n, name).and_then(|c| c.text()).map(str::trim)
}

fn numbers(s: Option<&str>) -> Vec<i64> {
    s.unwrap_or_default().split_whitespace().filter_map(|t| t.parse().ok()).collect()
}

/// The `Properties` of a note, beat or staff by name.
fn props<'a, 'b>(n: Node<'a, 'b>) -> HashMap<&'a str, Node<'a, 'b>> {
    child(n, "Properties").map(|p| p.children().filter(|c| c.has_tag_name("Property")).filter_map(|c| Some((c.attribute("name")?, c))).collect()).unwrap_or_default()
}

fn by_id<'a, 'b>(doc: &'a Document<'b>, item: &str) -> HashMap<i64, Node<'a, 'b>> {
    doc.descendants().filter(|n| n.has_tag_name(item)).filter_map(|n| Some((n.attribute("id")?.parse().ok()?, n))).collect()
}

fn tracks<'a, 'b>(doc: &'a Document<'b>) -> Vec<Node<'a, 'b>> {
    doc.descendants().filter(|n| n.has_tag_name("Track") && n.attribute("id").is_some()).collect()
}

/// Open strings (lowest first) and capo of a track.
fn staff(t: Node) -> (Vec<u8>, u8) {
    let p = child(t, "Staves").and_then(|s| child(s, "Staff")).map(props).unwrap_or_default();
    let tuning = p.get("Tuning").map(|n| numbers(text(*n, "Pitches")).into_iter().map(|v| v.clamp(0, 127) as u8).collect()).unwrap_or_default();
    let capo = p.get("CapoFret").and_then(|n| text(*n, "Fret")?.parse::<i64>().ok()).unwrap_or(0).clamp(0, 24) as u8;
    (tuning, capo)
}

fn percussion(t: Node) -> bool {
    child(t, "InstrumentSet").and_then(|s| text(s, "Type")).is_some_and(|t| t == "drumKit")
}

pub(crate) fn inspect(bytes: &[u8]) -> Result<Info, ImportError> {
    with_doc(bytes, |doc| {
        let score = doc.descendants().find(|n| n.has_tag_name("Score"));
        let field = |name| score.and_then(|s| text(s, name)).unwrap_or_default().to_owned();
        let tracks = tracks(doc)
            .into_iter()
            .map(|t| {
                let (tuning, capo) = staff(t);
                TrackInfo { name: text(t, "Name").unwrap_or_default().to_owned(), strings: tuning.len(), tuning, capo, percussion: percussion(t) }
            })
            .collect();
        Ok(Info { title: field("Title"), artist: field("Artist"), tracks })
    })
}

/// Ticks of a rhythm: its note value, dots and tuplet.
fn rhythm_ticks(r: Node) -> i64 {
    let value = match text(r, "NoteValue") {
        Some("Whole") => 1,
        Some("Half") => 2,
        Some("Quarter") => 4,
        Some("Eighth") => 8,
        Some("16th") => 16,
        Some("32nd") => 32,
        Some("64th") => 64,
        _ => 4,
    };
    let dots = child(r, "AugmentationDot").and_then(|d| d.attribute("count")?.parse().ok()).unwrap_or(0);
    let (enters, times) = child(r, "PrimaryTuplet").and_then(|t| Some((t.attribute("num")?.parse().ok()?, t.attribute("den")?.parse().ok()?))).unwrap_or((1, 1));
    Duration::file_ticks(value, dots, enters, times).unwrap_or(48)
}

fn flag(p: &HashMap<&str, Node>, name: &str) -> bool {
    p.contains_key(name)
}

fn float(p: &HashMap<&str, Node>, name: &str) -> Option<f64> {
    text(*p.get(name)?, "Float")?.parse().ok()
}

/// The steps `(position, semitones)` of a bend and its first and last level in quarter tones.
type Bend = (Vec<(i64, i32)>, (i32, i32));

fn bend(p: &HashMap<&str, Node>) -> Option<Bend> {
    if !flag(p, "Bended") {
        return None;
    }
    let (o, m, d) = (float(p, "BendOriginValue")?, float(p, "BendMiddleValue").unwrap_or(0.0), float(p, "BendDestinationValue")?);
    let at = |name, default| (float(p, name).unwrap_or(default) / 100.0 * BEND_POSITIONS as f64).round() as i64;
    let semis = |v: f64| (v / BEND_UNIT).round() as i32;
    let pts = [(at("BendOriginOffset", 0.0), o), (at("BendMiddleOffset1", 50.0), m), (at("BendMiddleOffset2", 50.0), m), (at("BendDestinationOffset", 100.0), d)];
    // Guitar Pro lays a plain two-point bend out with its middle halfway, at the first position: that is no step of its own.
    let plain = (m - (o + d) / 2.0).abs() < 1.0 && pts[1].0 == pts[2].0 && pts[1].0 <= 1;
    let mut steps: Vec<(i64, i32)> = Vec::new();
    for (k, (pos, v)) in pts.into_iter().enumerate() {
        if plain && matches!(k, 1 | 2) {
            continue;
        }
        let semis = semis(v);
        if steps.is_empty() && pos > 0 {
            steps.push((0, 0));
        }
        if steps.last().is_none_or(|l| l.1 != semis) {
            steps.push((pos.clamp(0, BEND_POSITIONS), semis));
        }
    }
    let ends = ((o / (BEND_UNIT / 2.0)).round() as i32, (d / (BEND_UNIT / 2.0)).round() as i32);
    (steps.len() > 1 || steps.first().is_some_and(|s| s.1 != 0)).then_some((steps, ends))
}

pub(crate) fn read(bytes: &[u8], index: usize) -> Result<Score, ImportError> {
    with_doc(bytes, |doc| {
        let all = tracks(doc);
        let track = *all.get(index).ok_or_else(|| ImportError("No such track".into()))?;
        let (tuning, capo) = staff(track);
        if percussion(track) || tuning.is_empty() {
            return Err(ImportError("Percussion tracks cannot be imported".into()));
        }
        let (bars_by, voices, beats, notes, rhythms) = (by_id(doc, "Bar"), by_id(doc, "Voice"), by_id(doc, "Beat"), by_id(doc, "Note"), by_id(doc, "Rhythm"));
        let masters: Vec<Node> = doc.descendants().find(|n| n.has_tag_name("MasterBars")).map(|m| m.children().filter(|c| c.has_tag_name("MasterBar")).collect()).unwrap_or_default();
        if masters.len() > MAX_MEASURES {
            return Err(ImportError("too many measures".into()));
        }
        let mut tempos: HashMap<i64, f64> = HashMap::new();
        for a in doc.descendants().filter(|n| n.has_tag_name("Automation") && text(*n, "Type") == Some("Tempo")) {
            let mut v = text(a, "Value").unwrap_or_default().split_whitespace();
            let bpm: f64 = v.next().and_then(|t| t.parse().ok()).unwrap_or(0.0);
            let unit = match v.next() {
                Some("1") => 0.5,
                Some("3") => 1.5,
                Some("4") => 2.0,
                Some("5") => 3.0,
                _ => 1.0,
            };
            if bpm > 0.0 {
                tempos.insert(text(a, "Bar").and_then(|b| b.parse().ok()).unwrap_or(0), bpm * unit);
            }
        }

        let mut warn = Warnings::default();
        let (mut bad_sig, mut skipped, mut marks, mut strokes) = (0, 0, 0, 0);
        let mut running = 120.0;
        let mut bars: Vec<Bar> = Vec::new();
        for (i, m) in masters.iter().enumerate() {
            let mut sig = text(*m, "Time").and_then(|t| t.split_once('/')).and_then(|(n, d)| Some(TimeSignature::new(n.trim().parse().ok()?, d.trim().parse().ok()?))).unwrap_or(TimeSignature::COMMON);
            if !sig.is_valid() {
                bad_sig += 1;
                sig = TimeSignature::COMMON;
            }
            running = tempos.get(&(i as i64)).copied().unwrap_or(running);
            let repeat = child(*m, "Repeat");
            let attr = |name| repeat.and_then(|r| r.attribute(name)) == Some("true");
            let plays: u8 = repeat.and_then(|r| r.attribute("count")?.parse().ok()).unwrap_or(2);
            let ending = numbers(text(*m, "AlternateEndings")).into_iter().filter(|n| (1..=8).contains(n)).fold(0u8, |acc, n| acc | 1 << (n - 1));
            let mut bar = Bar { open: attr("start"), close: if attr("end") { plays.max(2) } else { 0 }, ending, sig, tempo: Some(running), let_ring: false, len: 0, pieces: Vec::new() };

            let mut pending: Vec<Grace> = Vec::new();
            let bar_node = numbers(text(*m, "Bars")).get(index).and_then(|id| bars_by.get(id));
            for voice in numbers(bar_node.and_then(|b| text(*b, "Voices"))).iter().filter_map(|id| voices.get(id)) {
                let mut at = 0;
                for beat in numbers(text(*voice, "Beats")).iter().filter_map(|id| beats.get(id)) {
                    let len = child(*beat, "Rhythm").and_then(|r| rhythms.get(&r.attribute("ref")?.parse().ok()?)).map_or(48, |r| rhythm_ticks(*r));
                    let beat_props = props(*beat);
                    let stroke = beat_props.get("Brush").and_then(|b| text(*b, "Direction")).map(|d| d == "Up");
                    let slap = match (flag(&beat_props, "Slapped"), flag(&beat_props, "Popped")) {
                        (true, _) => Some(Technique::Slap),
                        (_, true) => Some(Technique::Pop),
                        _ => None,
                    };
                    let grace = text(*beat, "GraceNotes");
                    let first = bar.pieces.len();
                    let mut count = 0;
                    for note in numbers(text(*beat, "Notes")).iter().filter_map(|id| notes.get(id)) {
                        let p = props(*note);
                        let string = p.get("String").and_then(|n| text(*n, "String")?.parse::<usize>().ok()).filter(|s| *s < tuning.len());
                        let fret = p.get("Fret").and_then(|n| text(*n, "Fret")?.parse::<i64>().ok());
                        let (Some(s), Some(fret)) = (string, fret) else {
                            skipped += 1;
                            continue;
                        };
                        let value = fret.clamp(0, 99) as u8;
                        let fret = capo.saturating_add(value);
                        let (midi, place) = (tuning[s].saturating_add(fret), Some((s as u8, fret)));
                        let flags = p.get("Slide").and_then(|n| text(*n, "Flags")?.parse::<u32>().ok()).unwrap_or(0);
                        let tie = child(*note, "Tie");
                        let tie_attr = |name| tie.and_then(|t| t.attribute(name)) == Some("true");
                        if grace.is_some() {
                            pending.push(Grace {
                                legato: flag(&p, "HopoOrigin"),
                                slide: flags & 3 != 0,
                                midi,
                                place,
                                dead: flag(&p, "Muted"),
                                ghost: text(*note, "AntiAccent") == Some("Normal"),
                                early: grace == Some("BeforeBeat"),
                                len,
                            });
                            continue;
                        }
                        marks += usize::from(flags & 60 != 0);
                        let mut piece = Piece {
                            start: at,
                            len,
                            midi,
                            place,
                            tie_prev: tie_attr("destination"),
                            tie_next: tie_attr("origin"),
                            dead: flag(&p, "Muted"),
                            ghost: text(*note, "AntiAccent") == Some("Normal"),
                            palm: flag(&p, "PalmMuted"),
                            ring: child(*note, "LetRing").is_some(),
                            vibrato: child(*note, "Vibrato").is_some(),
                            stroke,
                            slap: if flag(&p, "Tapped") { Some(Technique::Tap) } else { slap },
                            slide_out: match flags & 3 {
                                1 => Some(Technique::ShiftSlide),
                                2 => Some(Technique::Slide),
                                _ => None,
                            },
                            legato_out: flag(&p, "HopoOrigin"),
                            ..Piece::default()
                        };
                        if let Some(kind) = p.get("HarmonicType").and_then(|n| text(*n, "HType")) {
                            let natural = kind == "Natural";
                            piece.harmonic = Some(!natural);
                            piece.midi = match (natural.then(|| node_semitones(value)).flatten(), natural) {
                                (Some(semis), _) => tuning[s].saturating_add(capo).saturating_add(semis),
                                (None, true) => piece.midi,
                                (None, false) => piece.midi.saturating_add(12),
                            };
                        }
                        if let Some((steps, ends)) = bend(&p) {
                            (piece.bend, piece.bend_ends) = (steps, Some(ends));
                        }
                        // Guitar Pro can list one held note twice in a beat, each with some of its marks.
                        if let Some(same) = bar.pieces[first..].iter_mut().find(|q| q.place == piece.place) {
                            (same.tie_prev, same.tie_next, same.legato_out) = (same.tie_prev | piece.tie_prev, same.tie_next | piece.tie_next, same.legato_out | piece.legato_out);
                            same.slide_out = same.slide_out.or(piece.slide_out);
                            continue;
                        }
                        bar.pieces.push(piece);
                        count += 1;
                    }
                    if count > 0 {
                        // The graces before this beat belong to its first note.
                        bar.pieces[first].graces.append(&mut pending);
                        strokes += usize::from(stroke.is_some() && count > 1);
                    }
                    if grace.is_none() {
                        at += len;
                    }
                }
                bar.len = bar.len.max(at);
            }
            bars.push(bar);
        }
        warn.add_n("Bars with an invalid time signature were read as 4/4", bad_sig);
        warn.add_n("Notes on a missing string were dropped", skipped);
        warn.add_n("Slide in/out marks are not read", marks);
        warn.add_n("Brush strokes start on the beat at the default speed: the file's speed and timing are not read", strokes);
        crate::score::spread_endings(&mut bars);
        Ok(Score { name: text(track, "Name").unwrap_or_default().to_owned(), tuning, capo, bars, warn, chords: Vec::new() })
    })
}
