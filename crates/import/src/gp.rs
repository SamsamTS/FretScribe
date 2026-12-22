//! Guitar Pro 3/4/5 through the `guitarpro` crate: one track of the song becomes a `Score`.

use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};

use fretscribe_core::TimeSignature;
use fretscribe_notation::staff::Duration;
use fretscribe_notation::tab::{file_string, node_semitones, BEND_POSITIONS};
use guitarpro::model::legacy::enums::GraceEffectTransition;
use guitarpro::{BeatStatus, BeatStrokeDirection, HarmonicType, NoteType, SlapEffect, SlideType, Song, Track};

use crate::score::{Bar, ChordName, Grace, Piece, Score, Warnings, MAX_MEASURES};
use crate::{ImportError, Info, TrackInfo};

fn load(bytes: &[u8]) -> Result<Song, ImportError> {
    let version = bytes.get(21).copied().unwrap_or(0);
    let read = move || {
        let mut song = Song::default();
        match version {
            b'3' => song.read_gp3(bytes),
            b'4' => song.read_gp4(bytes),
            b'5' => song.read_gp5(bytes),
            _ => return Err(ImportError("Only Guitar Pro 3, 4 and 5 files can be imported".into())),
        }
        .map(|()| song)
        .map_err(|e| ImportError(e.to_string()))
    };
    catch_unwind(AssertUnwindSafe(read)).unwrap_or_else(|_| Err(ImportError("The file is damaged".into())))
}

/// Open strings, lowest first.
fn tuning(t: &Track) -> Vec<u8> {
    let ns = t.strings.len();
    let mut open = vec![0; ns];
    for &(number, midi) in &t.strings {
        if let Some(slot) = usize::try_from(number).ok().filter(|n| (1..=ns).contains(n)).map(|n| file_string(ns, n)) {
            open[slot] = midi.max(0) as u8;
        }
    }
    open
}

fn capo(t: &Track) -> u8 {
    t.offset.clamp(0, 24) as u8
}

pub(crate) fn inspect(bytes: &[u8]) -> Result<Info, ImportError> {
    let song = load(bytes)?;
    let tracks = song.tracks.iter().map(|t| TrackInfo { name: t.name.clone(), strings: t.strings.len(), tuning: tuning(t), capo: capo(t), percussion: t.percussion_track }).collect();
    Ok(Info { title: song.name.clone(), artist: song.artist.clone(), tracks })
}

pub(crate) fn read(bytes: &[u8], index: usize) -> Result<Score, ImportError> {
    let song = load(bytes)?;
    let track = song.tracks.get(index).ok_or_else(|| ImportError("No such track".into()))?;
    if track.percussion_track || track.strings.is_empty() {
        return Err(ImportError("Percussion tracks cannot be imported".into()));
    }
    if song.measure_headers.len() > MAX_MEASURES {
        return Err(ImportError("too many measures".into()));
    }
    let (tuning, capo) = (tuning(track), capo(track));
    let ns = tuning.len();
    let mut warn = Warnings::default();
    let (mut bad_sig, mut skipped, mut strokes) = (0, 0, 0);
    let mut running = f64::from(song.tempo);
    let mut last: HashMap<usize, (u8, Option<(u8, u8)>)> = HashMap::new();
    // Where the latest piece of each string is: Guitar Pro flags only the tied note, so the one before gets `tie_next` here.
    let mut at_piece: HashMap<usize, (usize, usize)> = HashMap::new();
    let mut bars: Vec<Bar> = Vec::new();
    let mut chords: Vec<ChordName> = Vec::new();
    for (i, h) in song.measure_headers.iter().enumerate() {
        let sig = TimeSignature::new(h.time_signature.numerator.max(0) as u8, h.time_signature.denominator.value as u8);
        let sig = if sig.is_valid() {
            sig
        } else {
            bad_sig += 1;
            TimeSignature::COMMON
        };
        // Tempo changes sit on beats of any track.
        let change = song.tracks.iter().filter_map(|t| t.measures.get(i)).flat_map(|m| &m.voices).flat_map(|v| &v.beats).find_map(|b| b.effect.mix_table_change.as_ref()?.tempo.as_ref());
        if let Some(t) = change.filter(|t| t.value > 0) {
            running = f64::from(t.value);
        }
        let mut bar = Bar {
            open: h.repeat_open,
            close: if h.repeat_close >= 0 { (h.repeat_close as u8).saturating_add(1).max(2) } else { 0 },
            ending: h.repeat_alternative,
            sig,
            tempo: Some(running),
            let_ring: false,
            len: 0,
            pieces: Vec::new(),
        };
        for voice in track.measures.get(i).map(|m| m.voices.as_slice()).unwrap_or_default() {
            let mut at = 0;
            for beat in voice.beats.iter().filter(|b| b.status != BeatStatus::Empty) {
                let d = &beat.duration;
                let dots = if d.double_dotted { 2 } else { u8::from(d.dotted) };
                let len = Duration::file_ticks(d.value, dots, d.tuplet_enters, d.tuplet_times).unwrap_or(48);
                if let Some(name) = beat.effect.chord.as_ref().map(|c| c.name.trim()).filter(|n| !n.is_empty()) {
                    chords.push(ChordName { bar: i, at, name: name.to_owned() });
                }
                if beat.status == BeatStatus::Normal {
                    for n in &beat.notes {
                        let Some(s) = usize::try_from(n.string).ok().filter(|s| (1..=ns).contains(s)).map(|s| file_string(ns, s)) else {
                            skipped += 1;
                            continue;
                        };
                        let value = n.value.clamp(0, 99) as u8;
                        let fret = capo.saturating_add(value);
                        let e = &n.effect;
                        let tie = n.kind == NoteType::Tie;
                        let mut p = Piece {
                            stroke: match &beat.effect.stroke.direction {
                                BeatStrokeDirection::None => None,
                                d => Some(*d == BeatStrokeDirection::Up),
                            },
                            start: at,
                            len,
                            tie_prev: tie,
                            dead: n.kind == NoteType::Dead,
                            palm: e.palm_mute,
                            ring: e.let_ring,
                            vibrato: e.vibrato,
                            ghost: e.ghost_note,
                            slap: match beat.effect.slap_effect {
                                SlapEffect::Tapping => Some(fretscribe_core::Technique::Tap),
                                SlapEffect::Slapping => Some(fretscribe_core::Technique::Slap),
                                SlapEffect::Popping => Some(fretscribe_core::Technique::Pop),
                                SlapEffect::None => None,
                            },
                            ..Piece::default()
                        };
                        let open = tuning[s];
                        (p.midi, p.place) = match last.get(&s).filter(|_| tie) {
                            Some(&prev) => prev,
                            None => (open.saturating_add(fret), Some((s as u8, fret))),
                        };
                        if !tie {
                            if let Some(h) = &e.harmonic {
                                p.harmonic = Some(h.kind != HarmonicType::Natural);
                                p.midi = match (h.kind == HarmonicType::Natural).then(|| node_semitones(value)).flatten() {
                                    Some(semis) => open.saturating_add(capo).saturating_add(semis),
                                    None if h.kind == HarmonicType::Natural => p.midi,
                                    None => p.midi.saturating_add(12),
                                };
                            }
                        }
                        last.insert(s, (p.midi, p.place));
                        p.slide_out = e.slides.iter().find_map(|t| match t {
                            SlideType::ShiftSlideTo => Some(fretscribe_core::Technique::ShiftSlide),
                            SlideType::LegatoSlideTo => Some(fretscribe_core::Technique::Slide),
                            _ => None,
                        });
                        p.legato_out = e.hammer;
                        if let Some(b) = &e.bend {
                            let mut pts: Vec<_> = b.points.iter().map(|q| (i64::from(q.position).min(BEND_POSITIONS), (f64::from(q.value) / 2.0).round() as i32)).collect();
                            pts.sort_by_key(|q| q.0);
                            p.bend_ends = b.points.first().zip(b.points.last()).map(|(a, z)| (i32::from(a.value), i32::from(z.value)));
                            let mut steps: Vec<(i64, i32)> = Vec::new();
                            for (pos, semis) in pts {
                                if steps.is_empty() && pos > 0 {
                                    steps.push((0, 0));
                                }
                                if steps.last().is_none_or(|l| l.1 != semis) {
                                    steps.push((pos, semis));
                                }
                            }
                            if steps.len() > 1 || steps.first().is_some_and(|s| s.1 != 0) {
                                p.bend = steps;
                            }
                        }
                        if let Some(g) = &e.grace {
                            let fret = capo.saturating_add(g.fret.max(0) as u8);
                            p.graces.push(Grace {
                                midi: open.saturating_add(fret),
                                place: Some((s as u8, fret)),
                                dead: g.is_dead,
                                ghost: false,
                                early: !g.is_on_beat,
                                legato: g.transition == GraceEffectTransition::Hammer,
                                slide: g.transition == GraceEffectTransition::Slide,
                                len: i64::from(g.duration) * 3,
                            });
                        }
                        if let Some(&(b, k)) = at_piece.get(&s).filter(|_| tie) {
                            match bars.get_mut(b) {
                                Some(earlier) => earlier.pieces[k].tie_next = true,
                                None => bar.pieces[k].tie_next = true,
                            }
                        }
                        at_piece.insert(s, (i, bar.pieces.len()));
                        bar.pieces.push(p);
                    }
                }
                strokes += usize::from(beat.status == BeatStatus::Normal && beat.effect.stroke.direction != BeatStrokeDirection::None && beat.notes.len() > 1);
                at += len;
            }
            bar.len = bar.len.max(at);
        }
        bars.push(bar);
    }
    warn.add_n("Bars with an invalid time signature were read as 4/4", bad_sig);
    warn.add_n("Notes on a missing string were dropped", skipped);
    warn.add_n("Brush strokes start on the beat at the default speed: the file's speed and timing are not read", strokes);
    Ok(Score { name: track.name.clone(), tuning, capo, bars, warn, chords })
}
