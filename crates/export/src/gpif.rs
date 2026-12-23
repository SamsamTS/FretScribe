//! Guitar Pro 7+ (`.gp`): a zip around the GPIF XML, laid out the way Guitar Pro itself writes it. The track is `gpif/track.xml`.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write as _;

use crate::score::{Arp, Bar, Ev, Fx, Harmonic, Nt, Score, Slide};
use crate::ExportError;
use fretscribe_core::{Legato, Technique};
use fretscribe_notation::staff::{Duration, LinkKind};

const STEPS: [(&str, &str); 12] = [("C", ""), ("C", "#"), ("D", ""), ("D", "#"), ("E", ""), ("F", ""), ("F", "#"), ("G", ""), ("G", "#"), ("A", ""), ("A", "#"), ("B", "")];

fn text(s: &str) -> String {
    format!("<![CDATA[{}]]>", s.replace("]]>", "]]]]><![CDATA[>"))
}

/// Guitar Pro writes each pitch twice: as sounding (concert) and as written (an octave up for guitar).
fn pitch(name: &str, midi: u8, octave_up: u8) -> String {
    let (step, acc) = STEPS[usize::from(midi % 12)];
    format!("<Property name=\"{name}\"><Pitch><Step>{step}</Step><Accidental>{acc}</Accidental><Octave>{}</Octave></Pitch></Property>", midi / 12 + octave_up)
}

fn rhythm_xml(d: Duration) -> String {
    // MusicXML's names with a capital: Guitar Pro's.
    let name = d.base.name();
    let mut s = format!("<NoteValue>{}{}</NoteValue>", name[..1].to_uppercase(), &name[1..]);
    if d.dots > 0 {
        let _ = write!(s, "<AugmentationDot count=\"{}\" />", d.dots);
    }
    if d.triplet {
        s.push_str("<PrimaryTuplet num=\"3\" den=\"2\" />");
    }
    s
}

/// Bend values count 25 per quarter tone; offsets are percentages of the beat.
fn bend(graph: &[(i64, i32)], quick: bool) -> String {
    let value = |q: i32| f64::from(q) * 25.0;
    let offset = |p: i64| (p as f64 / 12.0 * 100.0).round();
    let (first, last) = (graph[0], graph[graph.len() - 1]);
    // A release ends just before the end of the note, as Guitar Pro writes it.
    let end = if quick {
        50.0
    } else if last.1 < first.1 {
        offset(last.0).min(99.0)
    } else {
        offset(last.0)
    };
    // The middle points as Guitar Pro lays them out: a peak (or dip) a third and two thirds of the way, a hold halfway, a plain two-point bend at 12.
    let peak = graph[1..graph.len() - 1].iter().map(|p| p.1).max_by_key(|&q| (q - first.1).abs());
    let (mid, at1, at2) = match peak {
        Some(q) => (q, (end / 3.0).round(), (end / 3.0).round() * 2.0),
        None if first.1 == last.1 => (first.1, 50.0, 50.0),
        None => ((first.1 + last.1) / 2, 12.0, 12.0),
    };
    let prop = |name: &str, v: f64| format!("<Property name=\"{name}\"><Float>{v}</Float></Property>");
    [
        "<Property name=\"Bended\"><Enable /></Property>".to_owned(),
        prop("BendOriginValue", value(first.1)),
        prop("BendOriginOffset", offset(first.0)),
        prop("BendMiddleValue", value(mid)),
        prop("BendMiddleOffset1", at1),
        prop("BendMiddleOffset2", at2),
        prop("BendDestinationValue", value(last.1)),
        prop("BendDestinationOffset", end),
    ]
    .concat()
}

fn note(nt: &Nt, tuning: &[u8], capo: u8, let_ring: bool, hopo_dest: bool) -> Option<String> {
    let (string, fret) = nt.placement?;
    let fx = &nt.fx;
    let hopo = |l: Option<Legato>| l.is_some_and(|l| matches!(l, Legato::HammerOn | Legato::PullOff));
    let midi = tuning.get(usize::from(string)).map_or(nt.midi, |&open| open + fret);
    let mut props = Vec::new();
    if !fx.graph.is_empty() && !fx.held {
        props.push(bend(&fx.graph, fx.quick));
    }
    props.push(pitch("ConcertPitch", midi, 0));
    props.push(format!("<Property name=\"Fret\"><Fret>{}</Fret></Property>", fret.saturating_sub(capo)));
    if let Some(h) = fx.harmonic {
        props.push(format!("<Property name=\"HarmonicType\"><HType>{}</HType></Property>", if h == Harmonic::Pinch { "Pinch" } else { "Natural" }));
    }
    if hopo(fx.legato_in) || hopo_dest {
        props.push("<Property name=\"HopoDestination\"><Enable /></Property>".into());
    }
    if hopo(fx.legato_out) {
        props.push("<Property name=\"HopoOrigin\"><Enable /></Property>".into());
    }
    props.push(format!("<Property name=\"Midi\"><Number>{midi}</Number></Property>"));
    if fx.dead {
        props.push("<Property name=\"Muted\"><Enable /></Property>".into());
    }
    if fx.palm_mute {
        props.push("<Property name=\"PalmMuted\"><Enable /></Property>".into());
    }
    let flags: u8 = [fx.slide_out, fx.slide_in.filter(|s| s.is_mark())].into_iter().flatten().map(Slide::flag).sum();
    if flags > 0 {
        props.push(format!("<Property name=\"Slide\"><Flags>{flags}</Flags></Property>"));
    }
    props.push(format!("<Property name=\"String\"><String>{string}</String></Property>"));
    if fx.slap == Some(Technique::Tap) {
        props.push("<Property name=\"Tapped\"><Enable /></Property>".into());
    }
    props.push(pitch("TransposedPitch", midi, 1));
    let mut s = String::new();
    if fx.ghost {
        s.push_str("<AntiAccent>Normal</AntiAccent>");
    }
    if nt.tie_prev || nt.tie_next {
        let _ = write!(s, "<Tie origin=\"{}\" destination=\"{}\" />", nt.tie_next, nt.tie_prev);
    }
    let _ = write!(s, "<Properties>{}</Properties>", props.concat());
    if fx.vibrato {
        s.push_str("<Vibrato>Slight</Vibrato>");
    }
    if let_ring {
        s.push_str("<LetRing />");
    }
    Some(s)
}

struct Writer<'a> {
    score: &'a Score,
    rhythms: Vec<String>,
    beats: Vec<String>,
    notes: Vec<String>,
    /// Whether the last note on each string was palm muted: a tied note carries it on.
    palm_muted: HashMap<u8, bool>,
}

impl Writer<'_> {
    fn rhythm(&mut self, d: Duration) -> usize {
        let xml = rhythm_xml(d);
        self.rhythms.iter().position(|r| *r == xml).unwrap_or_else(|| {
            self.rhythms.push(xml);
            self.rhythms.len() - 1
        })
    }

    /// The beat's notes, highest string first as Guitar Pro lists them.
    fn note_ids(&mut self, notes: &[&Nt], let_ring: bool, hopo_dest: bool) -> Vec<usize> {
        let mut notes = notes.to_vec();
        notes.sort_by_key(|n| std::cmp::Reverse(n.placement.map(|p| p.0)));
        let mut ids = Vec::new();
        for n in notes {
            let Some((string, _)) = n.placement else { continue };
            let mut n = n.clone();
            n.fx.palm_mute |= n.tie_prev && self.palm_muted.get(&string) == Some(&true);
            self.palm_muted.insert(string, n.fx.palm_mute);
            if let Some(xml) = note(&n, &self.score.tuning, self.score.capo, let_ring, hopo_dest) {
                self.notes.push(xml);
                ids.push(self.notes.len() - 1);
            }
        }
        ids
    }

    /// The ids of the beats an event becomes: its grace notes (each a beat of its own) then the event itself.
    fn beats_of(&mut self, e: &Ev, let_ring: bool) -> Vec<usize> {
        let mut out = Vec::new();
        // A grace note linked by a hammer-on or pull-off ends on the next note.
        let hopo = |l: Option<LinkKind>| matches!(l, Some(LinkKind::HammerOn | LinkKind::PullOff)).then_some(Legato::HammerOn);
        let mut hopo_dest = None;
        for g in &e.graces {
            let fx = Fx { dead: g.dead, ghost: g.ghost, slide_out: g.link.and_then(Slide::of), legato_out: hopo(g.link), legato_in: hopo_dest, ..Fx::default() };
            hopo_dest = hopo(g.link);
            let nt = Nt { midi: g.midi, placement: g.placement, tie_prev: false, tie_next: false, fx };
            let ids = self.note_ids(&[&nt], false, false);
            let kind = if g.slashed { "BeforeBeat" } else { "OnBeat" };
            // Inside a triplet a grace note is one too: Guitar Pro adds up a plain one there, and the bar comes out too long.
            let rhythm = self.rhythm(Duration { triplet: e.dur.triplet, ..g.dur });
            out.push(self.push_beat(&format!("<GraceNotes>{kind}</GraceNotes>"), rhythm, None, None, &ids, None));
        }
        let notes: Vec<&Nt> = if e.rest { Vec::new() } else { e.notes.iter().collect() };
        let ids = self.note_ids(&notes, let_ring, hopo_dest.is_some());
        let rhythm = self.rhythm(e.dur);
        let slap = notes.iter().find_map(|n| {
            n.fx.slap.and_then(|t| match t {
                Technique::Slap => Some("Slapped"),
                Technique::Pop => Some("Popped"),
                _ => None,
            })
        });
        out.push(self.push_beat("", rhythm, e.arp.filter(|_| !ids.is_empty()), e.chord.as_deref(), &ids, slap));
        out
    }

    fn push_beat(&mut self, head: &str, rhythm: usize, arp: Option<Arp>, chord: Option<&str>, ids: &[usize], slap: Option<&str>) -> usize {
        let mut s = format!("{head}<Rhythm ref=\"{rhythm}\" />");
        // A chord name is a text over the beat.
        if let Some(name) = chord {
            let _ = write!(s, "<FreeText>{}</FreeText>", name.replace('&', "&amp;").replace('<', "&lt;"));
        }
        if !ids.is_empty() {
            let _ = write!(s, "<Notes>{}</Notes>", ids.iter().map(usize::to_string).collect::<Vec<_>>().join(" "));
        }
        // A brush stroke: its direction, the time between two strings (in 1/1920 of a whole note) and whether it starts on the beat.
        let slap = slap.map(|n| format!("<Property name=\"{n}\"><Enable /></Property>")).unwrap_or_default();
        if let Some(a) = arp {
            let _ = write!(
                s,
                "<Properties><Property name=\"Brush\"><Direction>{}</Direction></Property>{slap}</Properties><XProperties><XProperty id=\"687935489\"><Int>{}</Int></XProperty><XProperty id=\"687935490\"><Float>{}</Float></XProperty></XProperties>",
                if a.up { "Up" } else { "Down" },
                1920 / u32::from(a.value()),
                u8::from(!a.before_beat)
            );
        } else if !slap.is_empty() {
            let _ = write!(s, "<Properties>{slap}</Properties>");
        }
        self.beats.push(s);
        self.beats.len() - 1
    }
}

fn master_bar(i: usize, bars: &[Bar]) -> String {
    let bar = &bars[i];
    let mut s = String::new();
    if bar.ending > 0 {
        let _ = write!(s, "<AlternateEndings>{}</AlternateEndings>", (0..8).filter(|b| bar.ending >> b & 1 != 0).map(|b| (b + 1).to_string()).collect::<Vec<_>>().join(" "));
    }
    let _ = write!(s, "<Time>{}/{}</Time>", bar.time_sig.numerator, bar.time_sig.denominator);
    if bar.repeat_open || bar.repeat_close > 0 {
        // The opening bar carries the plays of the repeat it opens.
        let plays = if bar.repeat_close > 0 { bar.repeat_close } else { bars[i..].iter().find(|b| b.repeat_close > 0).map_or(2, |b| b.repeat_close) };
        let _ = write!(s, "<Repeat start=\"{}\" end=\"{}\" count=\"{plays}\" />", bar.repeat_open, bar.repeat_close > 0);
    }
    let _ = write!(s, "<Bars>{i}</Bars>");
    s
}

fn tempo_automations(bars: &[Bar]) -> String {
    let mut s = String::new();
    let mut prev = None;
    for (i, bar) in bars.iter().enumerate() {
        let bpm = bar.tempo.round() as i32;
        if prev != Some(bpm) {
            let at = if i == 0 { String::new() } else { format!("<Bar>{i}</Bar><Position>0</Position>") };
            let _ = write!(s, "<Automation><Type>Tempo</Type>{at}<Value>{bpm} 2</Value></Automation>");
            prev = Some(bpm);
        }
    }
    s
}

fn track(score: &Score) -> String {
    let tuning = score.tuning.iter().map(u8::to_string).collect::<Vec<_>>().join(" ");
    include_str!("gpif/track.xml").replace("{CAPO}", &score.capo.to_string()).replace("{TUNING}", &tuning)
}

fn gpif(score: &Score, w: &mut Writer, bars: &[Bar]) -> String {
    let (mut bar_xml, mut voice_xml, mut master_xml) = (String::new(), String::new(), String::new());
    for (i, bar) in bars.iter().enumerate() {
        let mut ids: Vec<usize> = bar.events.iter().flat_map(|e| w.beats_of(e, bar.let_ring)).collect();
        if ids.is_empty() {
            let whole = Duration { base: fretscribe_notation::staff::Base::Whole, dots: 0, triplet: false };
            let rhythm = w.rhythm(whole);
            ids.push(w.push_beat("", rhythm, None, None, &[], None));
        }
        let _ = write!(bar_xml, "<Bar id=\"{i}\"><Voices>{i}</Voices></Bar>");
        let _ = write!(voice_xml, "<Voice id=\"{i}\"><Beats>{}</Beats></Voice>", ids.iter().map(usize::to_string).collect::<Vec<_>>().join(" "));
        let _ = write!(master_xml, "<MasterBar>{}</MasterBar>", master_bar(i, bars));
    }
    let list = |tag: &str, item: &str, xs: &[String]| format!("<{tag}s>{}</{tag}s>", xs.iter().enumerate().map(|(i, x)| format!("<{item} id=\"{i}\">{x}</{item}>")).collect::<String>());
    let credit = format!("Made with FretScribe - {}", crate::HOMEPAGE);
    let info = [
        ("Title", score.title.as_str()),
        ("SubTitle", ""),
        ("Artist", score.artist.as_str()),
        ("Album", ""),
        ("Words", ""),
        ("Music", ""),
        ("WordsAndMusic", ""),
        ("Copyright", ""),
        ("Tabber", ""),
        ("Instructions", ""),
        ("Notices", credit.as_str()),
    ]
    .map(|(tag, v)| format!("<{tag}>{}</{tag}>", text(v)))
    .concat();
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<GPIF><GPVersion>7</GPVersion><GPRevision>1</GPRevision><Encoding><EncodingDescription>GP7</EncodingDescription></Encoding><Score>{info}</Score><MasterTrack><Tracks>0</Tracks><Automations>{}</Automations></MasterTrack><Tracks><Track id=\"0\">{}</Track></Tracks><MasterBars>{master_xml}</MasterBars><Bars>{bar_xml}</Bars><Voices>{voice_xml}</Voices>{}{}{}</GPIF>",
        tempo_automations(bars),
        track(score),
        list("Beat", "Beat", &w.beats),
        list("Note", "Note", &w.notes),
        list("Rhythm", "Rhythm", &w.rhythms),
    )
}

pub(crate) fn write(score: &Score) -> Result<Vec<u8>, ExportError> {
    let empty = Bar { time_sig: fretscribe_core::TimeSignature::COMMON, tempo: 120.0, let_ring: false, events: Vec::new(), repeat_open: false, repeat_close: 0, ending: 0 };
    let bars = if score.bars.is_empty() { std::slice::from_ref(&empty) } else { &score.bars[..] };
    let mut w = Writer { score, rhythms: Vec::new(), beats: Vec::new(), notes: Vec::new(), palm_muted: HashMap::new() };
    let xml = gpif(score, &mut w, bars);
    let files: [(&str, &[u8]); 2] = [("Content/score.gpif", xml.as_bytes()), ("VERSION", b"7.0")];
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let zip_err = |e: &dyn std::fmt::Display| ExportError::Write(e.to_string());
    for (name, bytes) in files {
        zip.start_file(name, options).map_err(|e| zip_err(&e))?;
        zip.write_all(bytes).map_err(|e| zip_err(&e))?;
    }
    Ok(zip.finish().map_err(|e| zip_err(&e))?.into_inner())
}
