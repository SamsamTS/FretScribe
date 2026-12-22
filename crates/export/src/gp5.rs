//! Guitar Pro 5 through the `guitarpro` crate.

use guitarpro::model::legacy::beat::BeatStroke;
use guitarpro::model::legacy::chord::Chord;
use guitarpro::model::legacy::effects::{BendEffect, BendPoint, GraceEffect, HarmonicEffect};
use guitarpro::model::legacy::enums::GraceEffectTransition;
use guitarpro::model::legacy::key_signature::Duration as GpDuration;
use guitarpro::model::legacy::mix_table::{MixTableChange, MixTableItem};
use guitarpro::{Beat, BeatStatus, BeatStrokeDirection, BendType, HarmonicType, Measure, MeasureHeader, Note, NoteType, SlapEffect, SlideType, Song, TimeSignature, Track, Voice};

use fretscribe_core::Legato;
use fretscribe_notation::staff::{Duration, LinkKind};
use fretscribe_notation::tab::file_string;

use crate::score::{count, Ev, Harmonic, Nt, Score, Slide};
use crate::ExportError;

const TICK: i64 = 20; // Guitar Pro ticks (960 per quarter) per layout tick (48 per quarter)

fn duration(d: Duration) -> GpDuration {
    let value = d.base.value();
    let (enters, times) = if d.triplet { (3, 2) } else { (1, 1) };
    GpDuration { value, dotted: d.dots == 1, double_dotted: d.dots >= 2, tuplet_enters: enters, tuplet_times: times, ..GpDuration::default() }
}

fn bend(graph: &[(i64, i32)]) -> BendEffect {
    let (first, last) = (graph[0].1, graph[graph.len() - 1].1);
    let kind = match first {
        0 => BendType::Bend,
        f if last < f => BendType::PrebendRelease,
        f if last == f => BendType::Bend,
        _ => BendType::Prebend,
    };
    let points: Vec<BendPoint> = graph.iter().map(|&(position, o)| BendPoint { position: position as u8, value: o.clamp(-24, 24) as i8, vibrato: false }).collect();
    let top = points.iter().map(|p| p.value).max().unwrap_or(0);
    BendEffect { kind, value: i16::from(top) * 25, points, ..BendEffect::default() }
}

fn note(nt: &Nt, strings: usize, capo: u8, let_ring: bool) -> Option<Note> {
    let (string, fret) = nt.placement?;
    let value = i16::from(fret.saturating_sub(capo));
    let mut n = Note {
        kind: if nt.tie_prev {
            NoteType::Tie
        } else if nt.fx.dead {
            NoteType::Dead
        } else {
            NoteType::Normal
        },
        string: file_string(strings, usize::from(string)) as i8,
        value,
        ..Note::default()
    };
    let (fx, e) = (&nt.fx, &mut n.effect);
    e.palm_mute = fx.palm_mute;
    e.vibrato = fx.vibrato;
    e.ghost_note = fx.ghost;
    e.let_ring = let_ring;
    e.hammer = fx.legato_out.is_some_and(|l| matches!(l, Legato::HammerOn | Legato::PullOff));
    e.slides = [fx.slide_out, fx.slide_in.filter(|s| s.is_mark())]
        .into_iter()
        .flatten()
        .map(|s| match s {
            Slide::Legato => SlideType::LegatoSlideTo,
            Slide::Shift => SlideType::ShiftSlideTo,
            Slide::FromBelow => SlideType::IntoFromBelow,
            Slide::FromAbove => SlideType::IntoFromAbove,
            Slide::OutDown => SlideType::OutDownwards,
            Slide::OutUp => SlideType::OutUpWards,
        })
        .collect();
    e.harmonic = fx.harmonic.map(|h| HarmonicEffect { kind: if h == Harmonic::Pinch { HarmonicType::Pinch } else { HarmonicType::Natural }, ..HarmonicEffect::default() });
    if !fx.graph.is_empty() {
        e.bend = Some(bend(&fx.graph));
    }
    Some(n)
}

/// A name without a diagram. The file has 22 bytes for it.
fn chord(name: &str) -> Chord {
    let name = name.replace('\u{266f}', "#").replace('\u{266d}', "b");
    let end = name.char_indices().map(|(i, c)| i + c.len_utf8()).take_while(|&end| end <= 22).last().unwrap_or(0);
    Chord { length: 6, new_format: Some(true), name: name[..end].to_owned(), first_fret: Some(0), strings: vec![-1; 6], show: Some(false), ..Chord::default() }
}

fn beat(e: &Ev, strings: usize, capo: u8, let_ring: bool, start: i64, dropped: &mut usize) -> Beat {
    let mut b = Beat { duration: duration(e.dur), start: Some(start), ..Beat::default() };
    b.notes = e.notes.iter().filter(|_| !e.rest).filter_map(|n| note(n, strings, capo, let_ring)).collect();
    b.status = if b.notes.is_empty() { BeatStatus::Rest } else { BeatStatus::Normal };
    if let (Some(g), Some(first)) = (e.graces.last(), b.notes.first_mut()) {
        let fret = g.placement.map_or(0, |(_, f)| f.saturating_sub(capo));
        let transition = match g.link {
            Some(LinkKind::Slide | LinkKind::ShiftSlide) => GraceEffectTransition::Slide,
            Some(LinkKind::HammerOn | LinkKind::PullOff) => GraceEffectTransition::Hammer,
            _ => GraceEffectTransition::None,
        };
        first.effect.grace = Some(GraceEffect {
            duration: (g.dur.ticks() * 16 / fretscribe_core::TICKS_PER_BEAT).clamp(1, 255) as u8,
            fret: fret as i8,
            is_dead: g.dead,
            is_on_beat: !g.slashed,
            transition,
            ..GraceEffect::default()
        });
    }
    if let Some(a) = e.arp {
        b.effect.stroke = BeatStroke { direction: if a.up { BeatStrokeDirection::Up } else { BeatStrokeDirection::Down }, value: a.value(), swap: false };
    }
    b.effect.slap_effect = match e.notes.iter().find_map(|n| n.fx.slap) {
        Some(fretscribe_core::Technique::Tap) => SlapEffect::Tapping,
        Some(fretscribe_core::Technique::Slap) => SlapEffect::Slapping,
        Some(fretscribe_core::Technique::Pop) => SlapEffect::Popping,
        _ => SlapEffect::None,
    };
    b.effect.chord = e.chord.as_deref().map(chord);
    *dropped += e.graces.len().saturating_sub(1);
    b
}

pub(crate) fn write(score: &Score) -> Result<(Vec<u8>, Vec<String>), ExportError> {
    let strings = score.tuning.len().max(1);
    let mut song = Song { name: score.title.clone(), artist: score.artist.clone(), tempo: score.bars.first().map_or(120, |b| b.tempo.round() as i16), ..Song::default() };
    song.notice = vec![format!("Made with FretScribe - {}", crate::HOMEPAGE)];
    // Guitar Pro 5 reads these as an int, a byte length, then the text; the crate writes the int and the text only.
    let sized = |s: &str| format!("{}{s}", char::from(s.len() as u8));
    song.tempo_name = sized("Moderate");
    let page = &mut song.page_setup;
    for s in [&mut page.title, &mut page.subtitle, &mut page.artist, &mut page.album, &mut page.words, &mut page.music, &mut page.word_and_music, &mut page.page_number] {
        *s = sized(s);
    }
    page.copyright = page.copyright.split('\n').map(sized).collect::<Vec<_>>().join("\n");
    let mut track = Track {
        name: "Guitar".into(),
        short_name: "Gtr".into(),
        offset: i32::from(score.capo),
        fret_count: 24,
        strings: score.tuning.iter().rev().enumerate().map(|(i, &m)| (i as i8 + 1, m as i8)).collect(),
        ..Track::default()
    };
    if track.strings.is_empty() {
        track.strings = vec![(1, 40)];
    }
    let (mut start, mut dropped) = (960_i64, 0);
    let strokes_before = score.bars.iter().flat_map(|b| &b.events).filter(|e| e.arp.is_some_and(|a| a.before_beat)).count();
    let mut prev_tempo = None;
    let empty = crate::score::Bar { time_sig: fretscribe_core::TimeSignature::COMMON, tempo: 120.0, let_ring: false, events: Vec::new(), repeat_open: false, repeat_close: 0, ending: 0 };
    let bars = if score.bars.is_empty() { std::slice::from_ref(&empty) } else { &score.bars[..] };
    for (i, bar) in bars.iter().enumerate() {
        let ts = TimeSignature { numerator: bar.time_sig.numerator as i8, denominator: GpDuration { value: u16::from(bar.time_sig.denominator), ..GpDuration::default() }, beams: vec![2, 2, 2, 2] };
        let header = MeasureHeader {
            number: i as u16 + 1,
            start,
            repeat_open: bar.repeat_open,
            repeat_close: if bar.repeat_close > 0 { bar.repeat_close as i8 - 1 } else { -1 },
            repeat_alternative: bar.ending,
            tempo: bar.tempo.round() as i32,
            time_signature: ts.clone(),
            ..MeasureHeader::default()
        };
        let mut voice = Voice::default();
        let mut at = start;
        for e in &bar.events {
            voice.beats.push(beat(e, strings, score.capo, bar.let_ring, at, &mut dropped));
            at += e.dur.ticks() * TICK;
        }
        if voice.beats.is_empty() {
            voice.beats.push(Beat { status: BeatStatus::Empty, start: Some(start), ..Beat::default() });
        }
        if let Some(first) = voice.beats.first_mut().filter(|_| prev_tempo.is_some_and(|t| t != bar.tempo.round() as i32)) {
            first.effect.mix_table_change =
                Some(MixTableChange { tempo: Some(MixTableItem { value: bar.tempo.round() as u8, duration: 0, all_tracks: true }), hide_tempo: false, ..MixTableChange::default() });
        }
        prev_tempo = Some(bar.tempo.round() as i32);
        track.measures.push(Measure { number: i + 1, start, header_index: i, time_signature: ts, voices: vec![voice], ..Measure::default() });
        song.measure_headers.push(header);
        start += i64::from(bar.time_sig.numerator) * 4 * 960 / i64::from(bar.time_sig.denominator);
    }
    song.tracks.push(track);
    let mut warnings = Vec::new();
    count(&mut warnings, strokes_before, "Brush strokes that end on the beat start on it in the Guitar Pro file (it has no such setting)");
    count(&mut warnings, dropped, "Grace notes beyond the first of a note were left out of the Guitar Pro file");
    let bytes = song.write((5, 1, 0), None).map_err(|e| ExportError::Write(e.to_string()))?;
    Ok((bytes, warnings))
}
