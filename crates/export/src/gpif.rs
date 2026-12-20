//! Guitar Pro 7+ (`.gp`): a zip around the GPIF XML, laid out the way Guitar Pro itself writes it. The fixed parts (page
//! layout, mixer, instrument) are the files in `gpif/`.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::Write as _;

use crate::score::{Bar, Ev, Harmonic, Nt, Score};
use crate::ExportError;
use fretscribe_core::Legato;
use fretscribe_notation::staff::Duration;

const FRETS: u8 = 24;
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
    let name = match d.base.value() {
        1 => "Whole",
        2 => "Half",
        4 => "Quarter",
        8 => "Eighth",
        16 => "16th",
        32 => "32nd",
        64 => "64th",
        _ => "128th",
    };
    let mut s = format!("<NoteValue>{name}</NoteValue>");
    if d.dots > 0 {
        let _ = write!(s, "<AugmentationDot count=\"{}\" />", d.dots);
    }
    if d.triplet {
        s.push_str("<PrimaryTuplet num=\"3\" den=\"2\" />");
    }
    s
}

/// Bend values count 25 per quarter tone; offsets are percentages of the beat.
fn bend(graph: &[(i64, i32)]) -> String {
    let value = |q: i32| f64::from(q) * 25.0;
    let offset = |p: i64| p as f64 / 12.0 * 100.0;
    let (first, last) = (graph[0], graph[graph.len() - 1]);
    // The middle is the point farthest from the first one, or the halfway point of a plain two-point bend.
    let mid = graph[1..graph.len() - 1].iter().copied().max_by_key(|p| (p.1 - first.1).abs()).unwrap_or(((first.0 + last.0) / 2, (first.1 + last.1) / 2));
    let prop = |name: &str, v: f64| format!("<Property name=\"{name}\"><Float>{v}</Float></Property>");
    [
        "<Property name=\"BendEnabled\"><Enable /></Property>".to_owned(),
        prop("BendOriginValue", value(first.1)),
        prop("BendOriginOffset", offset(first.0)),
        prop("BendMiddleValue", value(mid.1)),
        prop("BendMiddleOffset1", offset(mid.0)),
        prop("BendMiddleOffset2", offset(mid.0)),
        prop("BendDestinationValue", value(last.1)),
        prop("BendDestinationOffset", offset(last.0)),
    ]
    .concat()
}

fn note(nt: &Nt, tuning: &[u8], capo: u8, let_ring: bool) -> Option<String> {
    let (string, fret) = nt.placement?;
    let fx = &nt.fx;
    let hopo = |l: Option<Legato>| l.is_some_and(|l| matches!(l, Legato::HammerOn | Legato::PullOff));
    let midi = tuning.get(usize::from(string)).map_or(nt.midi, |&open| open + fret);
    let mut props = Vec::new();
    if !fx.graph.is_empty() {
        props.push(bend(&fx.graph));
    }
    props.push(pitch("ConcertPitch", midi, 0));
    props.push(format!("<Property name=\"Fret\"><Fret>{}</Fret></Property>", fret.saturating_sub(capo)));
    if let Some(h) = fx.harmonic {
        props.push(format!("<Property name=\"HarmonicType\"><HType>{}</HType></Property>", if h == Harmonic::Pinch { "Pinch" } else { "Natural" }));
    }
    if hopo(fx.legato_in) {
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
    if fx.slide_out {
        props.push("<Property name=\"Slide\"><Flags>1</Flags></Property>".into());
    }
    props.push(format!("<Property name=\"String\"><String>{string}</String></Property>"));
    props.push(pitch("TransposedPitch", midi, 1));
    let mut s = String::new();
    if nt.tie_prev || nt.tie_next {
        let _ = write!(s, "<Tie origin=\"{}\" destination=\"{}\" />", nt.tie_next, nt.tie_prev);
    }
    let _ = write!(s, "<InstrumentArticulation>0</InstrumentArticulation><Properties>{}</Properties>", props.concat());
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
    rhythm_ids: HashMap<String, usize>,
    beats: Vec<String>,
    notes: Vec<String>,
    dropped_graces: usize,
}

impl Writer<'_> {
    fn rhythm(&mut self, d: Duration) -> usize {
        let xml = rhythm_xml(d);
        let next = self.rhythms.len();
        let id = *self.rhythm_ids.entry(xml.clone()).or_insert(next);
        if id == next {
            self.rhythms.push(xml);
        }
        id
    }

    fn beat(&mut self, e: &Ev, let_ring: bool) -> usize {
        // Guitar Pro lists a chord from its highest string down.
        let mut chord: Vec<&Nt> = if e.rest { Vec::new() } else { e.notes.iter().collect() };
        chord.sort_by_key(|n| std::cmp::Reverse(n.placement.map(|p| p.0)));
        let ids: Vec<usize> = chord.into_iter().filter_map(|n| note(n, &self.score.tuning, self.score.capo, let_ring)).map(|xml| (self.notes.push(xml), self.notes.len() - 1).1).collect();
        let mut s = format!(
            "<Dynamic>MF</Dynamic><Rhythm ref=\"{}\" /><TransposedPitchStemOrientation>Downward</TransposedPitchStemOrientation><ConcertPitchStemOrientation>Undefined</ConcertPitchStemOrientation>",
            self.rhythm(e.dur)
        );
        if let Some(a) = e.arp.filter(|_| !ids.is_empty()) {
            let _ = write!(s, "<Brush>{}</Brush>", if a.up { "Up" } else { "Down" });
        }
        if !ids.is_empty() {
            let _ = write!(s, "<Notes>{}</Notes>", ids.iter().map(usize::to_string).collect::<Vec<_>>().join(" "));
        }
        s.push_str("<Properties><Property name=\"PrimaryPickupVolume\"><Float>0.500000</Float></Property><Property name=\"PrimaryPickupTone\"><Float>0.500000</Float></Property></Properties>");
        self.dropped_graces += e.graces.len();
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
    let _ = write!(s, "<Key><AccidentalCount>0</AccidentalCount><Mode>Major</Mode><TransposeAs>Sharps</TransposeAs></Key><Time>{}/{}</Time>", bar.time_sig.numerator, bar.time_sig.denominator);
    if bar.repeat_open || bar.repeat_close > 0 {
        // The opening bar carries the plays of the repeat it opens.
        let plays = if bar.repeat_close > 0 { bar.repeat_close } else { bars[i..].iter().find(|b| b.repeat_close > 0).map_or(2, |b| b.repeat_close) };
        let _ = write!(s, "<Repeat start=\"{}\" end=\"{}\" count=\"{plays}\" />", bar.repeat_open, bar.repeat_close > 0);
    }
    let _ = write!(
        s,
        "<Bars>{i}</Bars><XProperties>{}</XProperties>",
        [(1124139010_u32, 8), (1124139264, 2), (1124139265, 2), (1124139266, 2), (1124139267, 2)].map(|(id, v)| format!("<XProperty id=\"{id}\"><Int>{v}</Int></XProperty>")).concat()
    );
    s
}

fn tempo_automations(bars: &[Bar]) -> String {
    let mut s = String::new();
    let mut prev = None;
    for (i, bar) in bars.iter().enumerate() {
        let bpm = bar.tempo.round() as i32;
        if prev != Some(bpm) {
            let text = if i == 0 { "<Text>Moderate</Text>" } else { "" };
            let _ = write!(s, "<Automation><Type>Tempo</Type><Linear>false</Linear><Bar>{i}</Bar><Position>0</Position><Visible>true</Visible>{text}<Value>{bpm} 2</Value></Automation>");
            prev = Some(bpm);
        }
    }
    s
}

fn track(score: &Score) -> String {
    let flags: String = (0..score.tuning.len()).map(|_| '0').collect();
    let tuning = score.tuning.iter().map(u8::to_string).collect::<Vec<_>>().join(" ");
    include_str!("gpif/track.xml")
        .replace("{NAME}", &text("Guitar"))
        .replace("{SHORT}", &text("Gtr"))
        .replace("{CAPO}", &score.capo.to_string())
        .replace("{FRETS}", &FRETS.to_string())
        .replace("{FLAGS}", &flags)
        .replace("{TUNING}", &tuning)
}

fn gpif(score: &Score, w: &mut Writer, bars: &[Bar]) -> String {
    let (mut bar_xml, mut voice_xml, mut master_xml) = (String::new(), String::new(), String::new());
    for (i, bar) in bars.iter().enumerate() {
        let mut ids: Vec<usize> = bar.events.iter().map(|e| w.beat(e, bar.let_ring)).collect();
        if ids.is_empty() {
            let whole = Duration { base: fretscribe_notation::staff::Base::Whole, dots: 0, triplet: false };
            ids.push(w.beat(&Ev { dur: whole, rest: true, whole_bar: true, tuplet: None, graces: Vec::new(), notes: Vec::new(), arp: None, chord: None }, false));
        }
        let _ = write!(bar_xml, "<Bar id=\"{i}\"><Clef>G2</Clef><Voices>{i} -1 -1 -1</Voices></Bar>");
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
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<GPIF>{}<Score>{info}{}</Score><MasterTrack><Tracks>0</Tracks><Automations>{}</Automations>{}</MasterTrack><AudioTracks></AudioTracks><Tracks>{}</Tracks><MasterBars>{master_xml}</MasterBars><Bars>{bar_xml}</Bars><Voices>{voice_xml}</Voices>{}{}{}</GPIF>",
        include_str!("gpif/head.xml"),
        include_str!("gpif/score.xml"),
        tempo_automations(bars),
        include_str!("gpif/master_rse.xml"),
        track(score),
        list("Beat", "Beat", &w.beats),
        list("Note", "Note", &w.notes),
        list("Rhythm", "Rhythm", &w.rhythms),
    )
}

pub(crate) fn write(score: &Score) -> Result<(Vec<u8>, Vec<String>), ExportError> {
    let empty = Bar { time_sig: fretscribe_core::TimeSignature::COMMON, tempo: 120.0, let_ring: false, events: Vec::new(), repeat_open: false, repeat_close: 0, ending: 0 };
    let bars = if score.bars.is_empty() { std::slice::from_ref(&empty) } else { &score.bars[..] };
    let mut w = Writer { score, rhythms: Vec::new(), rhythm_ids: HashMap::new(), beats: Vec::new(), notes: Vec::new(), dropped_graces: 0 };
    let xml = gpif(score, &mut w, bars);
    let tempo = bars[0].tempo.round() as i32;
    let prefs = format!("{{\"tonality\":{{\"isActive\":false,\"value\":0}},\"tempo\":{{\"isActive\":false,\"mode\":\"Constant\",\"constantTempo\":{tempo},\"fromTempo\":70,\"toTempo\":100,\"step\":10,\"repeatCount\":1}},\"view\":{{\"globalViewHeight\":-1}}}}");
    let files: [(&str, &[u8]); 5] = [
        ("Content/LayoutConfiguration", &[0, 0, 0, 4, 1, 0, 255, 255, 0, 0, 0, 0]),
        ("Content/PartConfiguration", &[0, 0, 0, 2, 0, 0, 0, 0, 1, 3, 0, 0, 0, 0, 1, 3, 0, 0, 0, 1]),
        ("Content/Preferences.json", prefs.as_bytes()),
        ("Content/score.gpif", xml.as_bytes()),
        ("VERSION", b"7.0"),
    ];
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let zip_err = |e: &dyn std::fmt::Display| ExportError::Write(e.to_string());
    for (name, bytes) in files {
        zip.start_file(name, options).map_err(|e| zip_err(&e))?;
        zip.write_all(bytes).map_err(|e| zip_err(&e))?;
    }
    let mut warnings = Vec::new();
    crate::score::count(&mut warnings, w.dropped_graces, "Grace notes were left out of the Guitar Pro 7 file");
    crate::score::count(&mut warnings, score.bars.iter().flat_map(|b| &b.events).filter(|e| e.chord.is_some()).count(), "Chord names were left out of the Guitar Pro 7 file");
    Ok((zip.finish().map_err(|e| zip_err(&e))?.into_inner(), warnings))
}
