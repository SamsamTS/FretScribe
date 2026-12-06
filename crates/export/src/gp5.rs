//! Guitar Pro 5 through the `guitarpro` crate.

use guitarpro::model::legacy::enums::GraceEffectTransition;
use guitarpro::model::legacy::effects::{BendEffect, BendPoint, GraceEffect, HarmonicEffect};
use guitarpro::model::legacy::key_signature::Duration as GpDuration;
use guitarpro::model::legacy::mix_table::{MixTableChange, MixTableItem};
use guitarpro::{Beat, BeatStatus, BendType, HarmonicType, Measure, MeasureHeader, Note, NoteType, SlideType, Song, TimeSignature, Track, Voice};

use fretscribe_core::Legato;
use fretscribe_notation::staff::{Duration, LinkKind};
use fretscribe_notation::tab::{file_string, BEND_POSITIONS};

use crate::score::{count, Ev, Harmonic, Nt, Score};
use crate::ExportError;

const TICK: i64 = 20; // Guitar Pro ticks (960 per quarter) per layout tick (48 per quarter)

fn duration(d: Duration) -> GpDuration {
    let value = d.base.value();
    let (enters, times) = if d.triplet { (3, 2) } else { (1, 1) };
    GpDuration { value, dotted: d.dots == 1, double_dotted: d.dots >= 2, tuplet_enters: enters, tuplet_times: times, ..GpDuration::default() }
}

fn bend(offsets: &[i32], times: &[i64], pre: bool) -> BendEffect {
    let n = offsets.len();
    let kind = match (n, offsets.get(1).zip(offsets.get(2))) {
        (2, _) if pre => BendType::PrebendRelease,
        (2, _) if offsets[1] > 0 => BendType::Bend,
        (3, Some((a, b))) if b < a => BendType::BendRelease,
        (4, _) => BendType::BendReleaseBend,
        _ => BendType::None,
    };
    // Guitar Pro spreads a bend over the whole run of tied notes, so a step follows the chain's time. A point exactly on a
    // note boundary makes Guitar Pro 7 give the tied note a bend of its own: a rise ends just before the boundary and a
    // release (held until just before it) ends just after.
    let total = times.last().copied().filter(|&t| t > 0 && times.len() == n + 1).unwrap_or(1);
    let at = |k: usize| if times.len() == n + 1 { (2 * BEND_POSITIONS * times[k] + total) / (2 * total) } else { BEND_POSITIONS * k as i64 / n.saturating_sub(1).max(1) as i64 };
    let value = |o: i32| (2 * o).clamp(-24, 24) as i8;
    let mut points = vec![BendPoint { position: 0, value: value(offsets[0]), vibrato: false }];
    for k in 1..n {
        let (s, e) = if offsets[k] > offsets[k - 1] { (at(k) - 4, at(k) - 1) } else { (at(k) - 2, at(k) + 1) };
        let last = points.last().cloned().unwrap_or_default();
        if i64::from(last.position) < s {
            points.push(BendPoint { position: s as u8, ..last.clone() });
        }
        let end = e.clamp(i64::from(points.last().map_or(0, |p| p.position)) + 1, BEND_POSITIONS);
        match points.last_mut().filter(|p| i64::from(p.position) >= end) {
            Some(p) => p.value = value(offsets[k]),
            None => points.push(BendPoint { position: end as u8, value: value(offsets[k]), vibrato: false }),
        }
    }
    if let Some(l) = points.last().filter(|p| i64::from(p.position) < BEND_POSITIONS).cloned() {
        points.push(BendPoint { position: BEND_POSITIONS as u8, ..l });
    }
    let top = points.iter().map(|p| p.value).max().unwrap_or(0);
    BendEffect { kind, value: i16::from(top) * 25, points, ..BendEffect::default() }
}

fn note(nt: &Nt, strings: usize, capo: u8, let_ring: bool) -> Option<Note> {
    let (string, fret) = nt.placement?;
    let value = i16::from(fret.saturating_sub(capo));
    let mut n = Note { kind: if nt.tie_prev { NoteType::Tie } else if nt.fx.dead { NoteType::Dead } else { NoteType::Normal }, string: file_string(strings, usize::from(string)) as i8, value, ..Note::default() };
    let (fx, e) = (&nt.fx, &mut n.effect);
    e.palm_mute = fx.palm_mute;
    e.vibrato = fx.vibrato;
    e.let_ring = let_ring;
    e.hammer = fx.legato_out.is_some_and(|l| matches!(l, Legato::HammerOn | Legato::PullOff));
    if fx.slide_out {
        e.slides = vec![SlideType::ShiftSlideTo];
    }
    e.harmonic = fx.harmonic.map(|h| HarmonicEffect { kind: if h == Harmonic::Pinch { HarmonicType::Pinch } else { HarmonicType::Natural }, ..HarmonicEffect::default() });
    if fx.bend.len() > 1 {
        e.bend = Some(bend(&fx.bend, &fx.bend_t, fx.pre_bend));
    }
    Some(n)
}

fn beat(e: &Ev, strings: usize, capo: u8, let_ring: bool, start: i64, dropped: &mut usize) -> Beat {
    let mut b = Beat { duration: duration(e.dur), start: Some(start), ..Beat::default() };
    b.notes = e.notes.iter().filter(|_| !e.rest).filter_map(|n| note(n, strings, capo, let_ring)).collect();
    b.status = if b.notes.is_empty() { BeatStatus::Rest } else { BeatStatus::Normal };
    if let (Some(g), Some(first)) = (e.graces.last(), b.notes.first_mut()) {
        let fret = g.placement.map_or(0, |(_, f)| f.saturating_sub(capo));
        let transition = match g.link {
            Some(LinkKind::Slide) => GraceEffectTransition::Slide,
            Some(LinkKind::HammerOn | LinkKind::PullOff) => GraceEffectTransition::Hammer,
            _ => GraceEffectTransition::None,
        };
        first.effect.grace = Some(GraceEffect { duration: 4, fret: fret as i8, is_dead: g.dead, is_on_beat: !g.slashed, transition, ..GraceEffect::default() });
    }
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
    let mut prev_tempo = None;
    let empty = crate::score::Bar { time_sig: fretscribe_core::TimeSignature::COMMON, tempo: 120.0, let_ring: false, events: Vec::new() };
    let bars = if score.bars.is_empty() { std::slice::from_ref(&empty) } else { &score.bars[..] };
    for (i, bar) in bars.iter().enumerate() {
        let ts = TimeSignature { numerator: bar.time_sig.numerator as i8, denominator: GpDuration { value: u16::from(bar.time_sig.denominator), ..GpDuration::default() }, beams: vec![2, 2, 2, 2] };
        let header = MeasureHeader { number: i as u16 + 1, start, tempo: bar.tempo.round() as i32, time_signature: ts.clone(), ..MeasureHeader::default() };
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
            first.effect.mix_table_change = Some(MixTableChange { tempo: Some(MixTableItem { value: bar.tempo.round() as u8, duration: 0, all_tracks: true }), hide_tempo: false, ..MixTableChange::default() });
        }
        prev_tempo = Some(bar.tempo.round() as i32);
        track.measures.push(Measure { number: i + 1, start, header_index: i, time_signature: ts, voices: vec![voice], ..Measure::default() });
        song.measure_headers.push(header);
        start += i64::from(bar.time_sig.numerator) * 4 * 960 / i64::from(bar.time_sig.denominator);
    }
    song.tracks.push(track);
    let mut warnings = Vec::new();
    count(&mut warnings, dropped, "Grace notes beyond the first of a note were left out of the Guitar Pro file");
    let bytes = song.write((5, 1, 0), None).map_err(|e| ExportError::Write(e.to_string()))?;
    Ok((bytes, warnings))
}
