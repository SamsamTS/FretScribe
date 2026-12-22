//! MusicXML 4.0, partwise, one guitar part.

use std::fmt::Write;

use fretscribe_core::Legato;
use fretscribe_notation::staff::{spell, Duration, KeySignature, LinkKind};
use fretscribe_notation::tab::file_string;

use crate::score::{Bar, Ev, Grace, Harmonic, Nt, Score, Slide, Tup};
use crate::ExportOptions;

/// Divisions per quarter note: the layout's tick (48), so every engraved value is a whole number.
const DIVISIONS: i64 = 48;

fn esc(text: &str) -> String {
    text.chars()
        .filter_map(|c| match c {
            '&' => Some("&amp;".to_owned()),
            '<' => Some("&lt;".to_owned()),
            '>' => Some("&gt;".to_owned()),
            '"' => Some("&quot;".to_owned()),
            '\t' | '\n' | '\r' => Some(c.to_string()),
            c if (c as u32) < 0x20 => None,
            c => Some(c.to_string()),
        })
        .collect()
}

fn number(v: f64) -> String {
    let text = format!("{v:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

pub(crate) fn write(score: &Score, options: &ExportOptions) -> String {
    let tab = options.musicxml.tab_staff;
    let ns = score.tuning.len();
    let mut x = String::new();
    x.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE score-partwise PUBLIC \"-//Recordare//DTD MusicXML 4.0 Partwise//EN\" \"http://www.musicxml.org/dtds/partwise.dtd\">\n<score-partwise version=\"4.0\" xmlns:xlink=\"http://www.w3.org/1999/xlink\">\n");
    if !score.title.is_empty() {
        let _ = writeln!(x, "<work><work-title>{}</work-title></work>", esc(&score.title));
    }
    x.push_str("<identification>");
    if !score.artist.is_empty() {
        let _ = write!(x, "<creator type=\"composer\">{}</creator>", esc(&score.artist));
    }
    let _ = writeln!(
        x,
        "<encoding><software>FretScribe</software></encoding><miscellaneous><miscellaneous-field name=\"homepage\">{}</miscellaneous-field></miscellaneous></identification>",
        crate::HOMEPAGE
    );
    let _ = writeln!(x, "<credit page=\"1\"><credit-type>rights</credit-type><link xlink:href=\"{}\" xlink:type=\"simple\"/><credit-words justify=\"center\" valign=\"bottom\" font-size=\"8\">Made with FretScribe</credit-words></credit>", crate::HOMEPAGE);
    x.push_str("<part-list><score-part id=\"P1\"><part-name>Guitar</part-name></score-part></part-list>\n<part id=\"P1\">\n");
    let bars = &score.bars;
    for n in 0..bars.len().max(1) {
        let bar = bars.get(n);
        let _ = writeln!(x, "<measure number=\"{}\">", n + 1);
        let (before, after) = (n.checked_sub(1).and_then(|p| bars.get(p)), bars.get(n + 1));
        if let Some(bar) = bar {
            left_barline(&mut x, bar, before);
        }
        let sig = bar.map(|b| b.time_sig);
        let sig_changed = n == 0 || sig != bars.get(n - 1).map(|b| b.time_sig);
        if sig_changed {
            x.push_str("<attributes>");
            if n == 0 {
                let _ = write!(x, "<divisions>{DIVISIONS}</divisions><key><fifths>0</fifths></key>");
            }
            if let Some(s) = sig {
                let _ = write!(x, "<time><beats>{}</beats><beat-type>{}</beat-type></time>", s.numerator, s.denominator);
            }
            if n == 0 {
                attributes_first(&mut x, score, tab);
            }
            x.push_str("</attributes>\n");
        }
        if let Some(bar) = bar {
            if n == 0 || bars[n - 1].tempo != bar.tempo {
                let t = number(bar.tempo);
                let _ = writeln!(x, "<direction placement=\"above\"><direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>{t}</per-minute></metronome></direction-type><sound tempo=\"{t}\"/></direction>");
            }
            if bar.let_ring {
                x.push_str("<direction placement=\"above\"><direction-type><words>let ring</words></direction-type></direction>\n");
            }
            if bar.events.is_empty() {
                let ticks = i64::from(bar.time_sig.numerator) * 4 * DIVISIONS / i64::from(bar.time_sig.denominator);
                for staff in if tab { vec![Some(1), Some(2)] } else { vec![None] } {
                    measure_rest(&mut x, ticks, staff);
                    if staff == Some(1) {
                        let _ = writeln!(x, "<backup><duration>{ticks}</duration></backup>");
                    }
                }
            } else {
                events(&mut x, &bar.events, if tab { Some(1) } else { None }, ns);
                if tab {
                    let ticks = bar.events.iter().map(|e| e.dur.ticks()).sum::<i64>();
                    let _ = writeln!(x, "<backup><duration>{ticks}</duration></backup>");
                    events(&mut x, &bar.events, Some(2), ns);
                }
            }
        }
        if let Some(bar) = bar {
            right_barline(&mut x, bar, after);
        }
        x.push_str("</measure>\n");
    }
    x.push_str("</part>\n</score-partwise>\n");
    x
}

/// `1,3` for the passes of an ending mask.
fn ending_number(mask: u8) -> String {
    (0..8).filter(|k| mask >> k & 1 == 1).map(|k| (k + 1).to_string()).collect::<Vec<_>>().join(",")
}

/// The start of an ending and of a repeat, at the left of a measure.
fn left_barline(x: &mut String, bar: &Bar, before: Option<&Bar>) {
    let ending = bar.ending != 0 && before.is_none_or(|b| b.ending != bar.ending);
    if !bar.repeat_open && !ending {
        return;
    }
    x.push_str("<barline location=\"left\">");
    if bar.repeat_open {
        x.push_str("<bar-style>heavy-light</bar-style>");
    }
    if ending {
        let _ = write!(x, "<ending number=\"{}\" type=\"start\"/>", ending_number(bar.ending));
    }
    if bar.repeat_open {
        x.push_str("<repeat direction=\"forward\"/>");
    }
    x.push_str("</barline>\n");
}

/// The end of an ending and of a repeat, at the right of a measure.
fn right_barline(x: &mut String, bar: &Bar, after: Option<&Bar>) {
    let ending = bar.ending != 0 && after.is_none_or(|a| a.ending != bar.ending);
    if bar.repeat_close == 0 && !ending {
        return;
    }
    x.push_str("<barline location=\"right\">");
    if bar.repeat_close > 0 {
        x.push_str("<bar-style>light-heavy</bar-style>");
    }
    if ending {
        let _ = write!(x, "<ending number=\"{}\" type=\"{}\"/>", ending_number(bar.ending), if bar.repeat_close > 0 { "stop" } else { "discontinue" });
    }
    if bar.repeat_close > 0 {
        let _ = write!(x, "<repeat direction=\"backward\" times=\"{}\"/>", bar.repeat_close);
    }
    x.push_str("</barline>\n");
}

fn attributes_first(x: &mut String, score: &Score, tab: bool) {
    let octave = if score.octave_down { "<clef-octave-change>-1</clef-octave-change>" } else { "" };
    if tab {
        x.push_str("<staves>2</staves>");
        let _ = write!(x, "<clef number=\"1\"><sign>G</sign><line>2</line>{octave}</clef><clef number=\"2\"><sign>TAB</sign><line>5</line></clef>");
    } else {
        let _ = write!(x, "<clef><sign>G</sign><line>2</line>{octave}</clef>");
    }
    if score.tuning.is_empty() {
        return;
    }
    let number = if tab { " number=\"2\"" } else { "" };
    let _ = write!(x, "<staff-details{number}>");
    if tab {
        let _ = write!(x, "<staff-lines>{}</staff-lines>", score.tuning.len());
    }
    for (i, &midi) in score.tuning.iter().enumerate() {
        let s = spell(i32::from(midi), KeySignature(0));
        let alter = if s.alter == 0 { String::new() } else { format!("<tuning-alter>{}</tuning-alter>", s.alter) };
        let _ = write!(x, "<staff-tuning line=\"{}\"><tuning-step>{}</tuning-step>{alter}<tuning-octave>{}</tuning-octave></staff-tuning>", i + 1, step_name(s.letter), s.octave);
    }
    if score.capo > 0 {
        let _ = write!(x, "<capo>{}</capo>", score.capo);
    }
    x.push_str("</staff-details>");
}

fn step_name(letter: usize) -> char {
    ['C', 'D', 'E', 'F', 'G', 'A', 'B'][letter % 7]
}

fn events(x: &mut String, events: &[Ev], staff: Option<u8>, ns: usize) {
    for e in events {
        for g in &e.graces {
            grace(x, g, staff, ns);
        }
        if e.rest || e.notes.is_empty() {
            rest(x, e, staff);
            continue;
        }
        for (k, n) in e.notes.iter().enumerate() {
            note(x, e, n, k > 0, staff, ns);
        }
    }
}

fn pitch(x: &mut String, midi: u8) {
    let s = spell(i32::from(midi), KeySignature(0));
    let alter = if s.alter == 0 { String::new() } else { format!("<alter>{}</alter>", s.alter) };
    let _ = write!(x, "<pitch><step>{}</step>{alter}<octave>{}</octave></pitch>", step_name(s.letter), s.octave);
}

fn staff_tag(x: &mut String, staff: Option<u8>) {
    if let Some(s) = staff {
        let _ = write!(x, "<staff>{s}</staff>");
    }
}

fn measure_rest(x: &mut String, ticks: i64, staff: Option<u8>) {
    let _ = write!(x, "<note><rest measure=\"yes\"/><duration>{ticks}</duration>");
    staff_tag(x, staff);
    x.push_str("</note>\n");
}

fn rest(x: &mut String, e: &Ev, staff: Option<u8>) {
    if e.whole_bar {
        return measure_rest(x, e.dur.ticks(), staff);
    }
    let _ = write!(x, "<note><rest/><duration>{}</duration>", e.dur.ticks());
    type_and_modification(x, e.dur);
    staff_tag(x, staff);
    x.push_str("</note>\n");
}

fn type_and_modification(x: &mut String, d: Duration) {
    let _ = write!(x, "<type>{}</type>", d.base.name());
    for _ in 0..d.dots {
        x.push_str("<dot/>");
    }
    if d.triplet {
        x.push_str("<time-modification><actual-notes>3</actual-notes><normal-notes>2</normal-notes></time-modification>");
    }
}

/// MusicXML counts strings from the highest-pitched one.
fn string_fret(x: &mut String, placement: Option<(u8, u8)>, ns: usize) {
    if let Some((s, f)) = placement {
        let _ = write!(x, "<string>{}</string><fret>{f}</fret>", file_string(ns, usize::from(s)).max(1));
    }
}

/// `<notehead>` of a dead (x) and / or ghost (parenthesised) note.
fn notehead(x: &mut String, dead: bool, ghost: bool) {
    match (dead, ghost) {
        (true, _) => x.push_str(if ghost { "<notehead parentheses=\"yes\">x</notehead>" } else { "<notehead>x</notehead>" }),
        (false, true) => x.push_str("<notehead parentheses=\"yes\">normal</notehead>"),
        _ => {}
    }
}

/// A slide mark; a legato slide also carries a slur.
fn slide(x: &mut String, kind: Option<Slide>, tag: &str) {
    match kind {
        Some(Slide::Legato) => {
            let _ = write!(x, "<slide type=\"{tag}\"/><slur type=\"{tag}\"/>");
        }
        Some(Slide::Shift) => {
            let _ = write!(x, "<slide type=\"{tag}\"/>");
        }
        Some(Slide::FromBelow) => x.push_str("<articulations><scoop/></articulations>"),
        Some(Slide::FromAbove) => x.push_str("<articulations><plop/></articulations>"),
        Some(Slide::OutDown) => x.push_str("<articulations><falloff/></articulations>"),
        Some(Slide::OutUp) => x.push_str("<articulations><doit/></articulations>"),
        None => {}
    }
}

fn grace(x: &mut String, g: &Grace, staff: Option<u8>, ns: usize) {
    let _ = write!(x, "<note><grace{}/>", if g.slashed { " slash=\"yes\"" } else { "" });
    pitch(x, g.midi);
    let _ = write!(x, "<type>{}</type>", g.dur.base.name());
    notehead(x, g.dead, g.ghost);
    staff_tag(x, staff);
    if g.placement.is_some() || g.link.is_some() {
        x.push_str("<notations>");
        slide(x, g.link.and_then(Slide::of), "start");
        x.push_str("<technical>");
        string_fret(x, g.placement, ns);
        match g.link {
            Some(LinkKind::HammerOn) => x.push_str("<hammer-on type=\"start\"/>"),
            Some(LinkKind::PullOff) => x.push_str("<pull-off type=\"start\"/>"),
            _ => {}
        }
        x.push_str("</technical></notations>");
    }
    x.push_str("</note>\n");
}

fn note(x: &mut String, e: &Ev, n: &Nt, chord: bool, staff: Option<u8>, ns: usize) {
    x.push_str("<note>");
    if chord {
        x.push_str("<chord/>");
    }
    pitch(x, n.midi);
    let _ = write!(x, "<duration>{}</duration>", e.dur.ticks());
    if n.tie_prev {
        x.push_str("<tie type=\"stop\"/>");
    }
    if n.tie_next {
        x.push_str("<tie type=\"start\"/>");
    }
    type_and_modification(x, e.dur);
    notehead(x, n.fx.dead, n.fx.ghost);
    staff_tag(x, staff);
    let mut inner = String::new();
    if n.tie_prev {
        inner.push_str("<tied type=\"stop\"/>");
    }
    if n.tie_next {
        inner.push_str("<tied type=\"start\"/>");
    }
    if !chord {
        match e.tuplet {
            Some(Tup::Start) => inner.push_str("<tuplet type=\"start\" bracket=\"yes\"/>"),
            Some(Tup::Stop) => inner.push_str("<tuplet type=\"stop\"/>"),
            _ => {}
        }
    }
    if let Some(a) = e.arp {
        let _ = write!(inner, "<arpeggiate direction=\"{}\"/>", if a.up { "up" } else { "down" });
    }
    let f = &n.fx;
    slide(&mut inner, f.slide_in, "stop");
    slide(&mut inner, f.slide_out, "start");
    if f.vibrato {
        inner.push_str("<ornaments><wavy-line type=\"start\"/><wavy-line type=\"stop\"/></ornaments>");
    }
    let mut tech = String::new();
    string_fret(&mut tech, n.placement, ns);
    match f.harmonic {
        Some(Harmonic::Natural) => tech.push_str("<harmonic><natural/><sounding-pitch/></harmonic>"),
        Some(Harmonic::Pinch) => tech.push_str("<harmonic><artificial/><sounding-pitch/></harmonic>"),
        None => {}
    }
    if f.palm_mute {
        tech.push_str("<other-technical>palm mute</other-technical>");
    }
    match f.slap {
        Some(fretscribe_core::Technique::Tap) => tech.push_str("<tap/>"),
        Some(fretscribe_core::Technique::Slap) => tech.push_str("<other-technical>slap</other-technical>"),
        Some(fretscribe_core::Technique::Pop) => tech.push_str("<other-technical>pop</other-technical>"),
        _ => {}
    }
    for (kind, tag) in [(f.legato_in, "stop"), (f.legato_out, "start")] {
        match kind {
            Some(Legato::HammerOn) => {
                let _ = write!(tech, "<hammer-on type=\"{tag}\"/>");
            }
            Some(Legato::PullOff) => {
                let _ = write!(tech, "<pull-off type=\"{tag}\"/>");
            }
            None => {}
        }
    }
    if let (true, Some(&d)) = (f.pre_bend, f.bend.first()) {
        let _ = write!(tech, "<bend><bend-alter>{d}</bend-alter><pre-bend/></bend>");
    }
    for pair in f.bend.windows(2) {
        let delta = pair[1] - pair[0];
        let release = if delta < 0 { "<release/>" } else { "" };
        let _ = write!(tech, "<bend><bend-alter>{delta}</bend-alter>{release}</bend>");
    }
    if !tech.is_empty() {
        let _ = write!(inner, "<technical>{tech}</technical>");
    }
    if !inner.is_empty() {
        let _ = write!(x, "<notations>{inner}</notations>");
    }
    x.push_str("</note>\n");
}
