//! Grace notes (`Note.grace_of`) and forced hammer-ons / pull-offs, both added by hand.
//!
//! A grace note takes no rhythmic time. Its kind is its placement: an Acciaccatura is before the
//! beat (its end is where the note it leads into starts, several of them chain backwards, the last
//! added being the earliest), an Appoggiatura is on the beat (its start is the start of the main
//! note, over which it is drawn).

use std::collections::HashSet;

use thiserror::Error;

use crate::links::{legato_kind, strings_differ, LinkError, LinkType, MAX_FRET};
use crate::model::{GraceKind, GraceNote, Legato, Note, Project, TimePos, TICKS_PER_BEAT};
use crate::tempo::EPS;
use crate::tempo::{NoteTimes, TempoMap};
use crate::tracks::next_note_id;

pub const ACCIACCATURA_SEC: f64 = 0.04;
pub const APPOGGIATURA_SEC: f64 = 0.1;
const MIN_GRACE_SEC: f64 = 1e-3;

#[derive(Clone, Debug, Error, PartialEq)]
pub enum GraceError {
    #[error("note {0} does not exist")]
    UnknownNote(u64),
    #[error("a grace note cannot have a grace note")]
    MainIsGrace,
    #[error("note {0} is not a grace note")]
    NotGrace(u64),
    #[error("there is no room for the grace note")]
    NoRoom,
    #[error("the pitch is outside the MIDI range")]
    Pitch,
    #[error("that link is not possible here")]
    LinkInvalid,
    #[error("note {0} is already a grace note")]
    AlreadyGrace(u64),
    #[error("it has no link to a main note")]
    NoOutgoing,
    #[error("something links into it")]
    HasIncoming,
    #[error("it has grace notes of its own")]
    HasGraces,
    #[error("a dead or harmonic note cannot be a grace note")]
    Technique,
    #[error("its main note is itself a grace note")]
    MainOfGrace,
    #[error("it is longer than its main note")]
    LongerThanMain,
}

/// What became of the link of a note turned into a grace note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkChange {
    Kept,
    /// The old type is not possible from a grace note; legato took its place.
    Legato,
    Removed,
}

#[derive(Clone, Debug, Error, PartialEq)]
pub enum LegatoError {
    #[error(transparent)]
    Link(#[from] LinkError),
    #[error("the pitch direction does not match a {0:?}")]
    KindMismatch(Legato),
    /// The notes are on different strings; `candidates` are the destination's placements on the
    /// source's string (empty never happens: that is `LinkError::NoSameString`).
    #[error("the notes are on different strings")]
    NeedsSameString { candidates: Vec<(u8, u8)> },
}

impl From<LegatoError> for LinkError {
    fn from(e: LegatoError) -> Self {
        match e {
            LegatoError::Link(e) => e,
            _ => LinkError::NoSameString,
        }
    }
}

/// Link kinds tried, in this order, when a grace note gets its first link.
const DEFAULT_LINKS: [LinkType; 3] = [LinkType::Legato, LinkType::Slide, LinkType::Dashed];

/// The note a grace note leads into: the earliest group member (its main note or a sibling grace
/// note) starting after it.
pub fn grace_target_of(notes: &[Note], times: &NoteTimes, id: u64) -> Option<u64> {
    let main = notes.iter().find(|n| n.id == id)?.grace()?.main;
    let start = times.start_sec(id)?;
    notes
        .iter()
        .filter(|n| n.id == main || n.grace().is_some_and(|g| g.main == main))
        .filter_map(|n| Some((n.id, times.start_sec(n.id)?)))
        .filter(|&(other, s)| other != id && s > start - EPS)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(other, _)| other)
}

pub fn grace_default_sec(kind: GraceKind) -> f64 {
    match kind {
        GraceKind::Acciaccatura => ACCIACCATURA_SEC,
        GraceKind::Appoggiatura => APPOGGIATURA_SEC,
        GraceKind::StrokeDown | GraceKind::StrokeUp | GraceKind::PreBend => 0.0,
    }
}

/// A whole tone below the main note.
pub fn default_grace_midi(main_midi: u8) -> u8 {
    main_midi.saturating_sub(2)
}

impl Project {
    fn grace_siblings(&self, main: u64) -> Vec<u64> {
        self.notes.iter().filter(|n| n.grace().is_some_and(|g| g.main == main)).map(|n| n.id).collect()
    }

    /// Start (seconds) of the latest note before `limit` that is not part of the main note's group.
    fn previous_start(&self, times: &NoteTimes, main: u64, limit: f64) -> f64 {
        let group = self.grace_siblings(main);
        self.notes.iter().filter(|n| n.id != main && !group.contains(&n.id)).filter_map(|n| times.start_sec(n.id)).filter(|&s| s < limit - EPS).fold(f64::NEG_INFINITY, f64::max)
    }

    /// Where a grace note of `kind` is anchored (seconds) and how much room it has. Before the beat
    /// the anchor is the start of the nearest later grace note of the group, else of the main note,
    /// and the room runs back to the start of the previous note; on the beat the anchor is the start
    /// of the main note and the room is its length. `after` ignores the grace notes starting before it.
    fn grace_room(&self, times: &NoteTimes, main: u64, id: Option<u64>, kind: GraceKind, after: f64) -> Option<(f64, f64)> {
        let main_start = times.start_sec(main)?;
        if kind == GraceKind::Appoggiatura {
            return Some((main_start, times.end_sec(main)? - main_start));
        }
        let end = self
            .notes
            .iter()
            .filter(|n| Some(n.id) != id && n.grace().is_some_and(|g| g.main == main && g.kind == GraceKind::Acciaccatura))
            .filter_map(|n| times.start_sec(n.id))
            .filter(|&s| s > after + EPS)
            .fold(main_start, f64::min);
        Some((end, end - self.previous_start(times, main, end)))
    }

    /// Puts grace note `id` in place as `kind` with a length of at most `len_sec`, then re-checks
    /// its link.
    fn place_grace(&mut self, id: u64, kind: GraceKind, len_sec: f64, after: f64) -> Result<(), GraceError> {
        let main = self.grace_mut(id)?.grace().map_or(0, |g| g.main);
        let tempo = TempoMap::new(&self.measures);
        let times = NoteTimes::build(&self.notes, &tempo);
        let (anchor, room) = self.grace_room(&times, main, Some(id), kind, after).ok_or(GraceError::UnknownNote(main))?;
        // Shortest length: one tick (positions are whole ticks), but never below MIN_GRACE_SEC.
        let tick_sec = tempo.sec_per_beat[tempo.sec_to_beat_position(anchor).0] / TICKS_PER_BEAT as f64;
        let min = tick_sec.max(MIN_GRACE_SEC);
        let len = len_sec.min(if kind == GraceKind::Acciaccatura { room - min } else { room });
        if len < min - 1e-9 {
            return Err(GraceError::NoRoom);
        }
        let (start, end) = if kind == GraceKind::Acciaccatura { (anchor - len, anchor) } else { (anchor, anchor + len) };
        let (start, end) = (tempo.sec_to_pos(start), tempo.sec_to_pos(end));
        let note = self.grace_mut(id)?;
        (note.start, note.end) = (start, end);
        if let Some(g) = &mut note.grace_of {
            g.kind = kind;
        }
        self.refresh_grace_link(id);
        self.resolve_overlaps(&[id]);
        Ok(())
    }

    /// Creates a grace note with the kind's default length (at most half the room): before the beat
    /// it ends where the earliest existing grace note of `main` starts (or at the main note), on the
    /// beat it starts with the main note.
    pub fn add_grace_note(&mut self, main: u64, midi: Option<u8>, kind: GraceKind) -> Result<u64, GraceError> {
        let main_note = self.note(main).ok_or(GraceError::UnknownNote(main))?;
        if main_note.grace_of.is_some() {
            return Err(GraceError::MainIsGrace);
        }
        let midi = midi.unwrap_or_else(|| default_grace_midi(main_note.midi));
        if midi > 127 {
            return Err(GraceError::Pitch);
        }
        let id = next_note_id(self);
        let mut note = Note::new(id, midi, main_note.start, main_note.end);
        note.grace_of = Some(GraceNote { main, kind, on_beat: false });
        self.notes.push(note);
        let times = self.note_times();
        let room = self.grace_room(&times, main, Some(id), kind, f64::NEG_INFINITY).map_or(0.0, |r| r.1);
        let placed = self.place_grace(id, kind, grace_default_sec(kind).min(room / 2.0), f64::NEG_INFINITY);
        if let Err(e) = placed {
            self.remove_note_set(&HashSet::from([id]));
            return Err(e);
        }
        let link = self.default_grace_link(id);
        let _ = self.set_grace_link(id, link);
        Ok(id)
    }

    /// The pre-bend grace note of `main`.
    pub fn pre_bend_of(&self, main: u64) -> Option<&Note> {
        self.notes.iter().find(|n| n.grace_of.is_some_and(|g| g.main == main && g.kind == GraceKind::PreBend))
    }

    /// The pitch `main` is allowed a pre-bend at: its tick, or why it has no room or is not eligible.
    fn pre_bend_ticks(&self, main: u64) -> Result<(TimePos, TimePos), GraceError> {
        let m = self.note(main).ok_or(GraceError::UnknownNote(main))?;
        if m.grace_of.is_some() {
            return Err(GraceError::MainIsGrace);
        }
        if m.technique.is_some_and(crate::model::Technique::blocks_links) {
            return Err(GraceError::Technique);
        }
        if self.pre_bend_of(main).is_some() {
            return Err(GraceError::AlreadyGrace(main));
        }
        let tempo = TempoMap::new(&self.measures);
        let start_sec = tempo.pos_to_sec(m.start);
        let tick = tempo.sec_per_beat[tempo.sec_to_beat_position(start_sec).0] / TICKS_PER_BEAT as f64;
        let stop = tempo.sec_to_pos(start_sec + tick);
        if tempo.pos_to_beats(stop) >= tempo.pos_to_beats(m.end) {
            return Err(GraceError::NoRoom);
        }
        Ok((m.start, stop))
    }

    pub fn can_pre_bend(&self, main: u64) -> bool {
        self.pre_bend_ticks(main).is_ok()
    }

    /// Adds the pre-bend of `main` (the fretted pitch it bends from, default a whole tone below): one tick at its start.
    pub fn add_pre_bend(&mut self, main: u64, midi: Option<u8>) -> Result<u64, GraceError> {
        let (start, stop) = self.pre_bend_ticks(main)?;
        let midi = midi.unwrap_or_else(|| default_grace_midi(self.note(main).map_or(0, |m| m.midi)));
        let id = next_note_id(self);
        let mut note = Note::new(id, midi, start, stop);
        note.grace_of = Some(GraceNote { main, kind: GraceKind::PreBend, on_beat: false });
        self.notes.push(note);
        Ok(id)
    }

    /// Removes the pre-bend of `main`, if any.
    pub fn remove_pre_bend(&mut self, main: u64) -> bool {
        let id = self.pre_bend_of(main).map(|n| n.id);
        id.is_some_and(|id| {
            self.remove_note_set(&HashSet::from([id]));
            true
        })
    }

    /// Re-times a grace note: `kind` decides the side of the beat, `len_sec` its length (limited by
    /// the room).
    pub fn set_grace_timing(&mut self, id: u64, kind: GraceKind, len_sec: f64) -> Result<(), GraceError> {
        if !kind.is_timed() || self.note(id).and_then(|n| n.grace_of).is_some_and(|g| !g.kind.is_timed()) {
            return Err(GraceError::NotGrace(id));
        }
        let after = self.note_times().start_sec(id).unwrap_or(f64::NEG_INFINITY);
        self.place_grace(id, kind, len_sec, after)
    }

    pub fn grace_target(&self, id: u64) -> Option<u64> {
        grace_target_of(&self.notes, &self.note_times(), id)
    }

    pub fn grace_link(&self, id: u64) -> LinkType {
        self.link_of(id).map_or(LinkType::Dashed, |l| l.1)
    }

    /// Replaces the grace note's link; refused when `link` is not valid.
    pub fn set_grace_link(&mut self, id: u64, link: LinkType) -> Result<(), GraceError> {
        self.grace_mut(id)?;
        if !self.valid_links(id).contains(&link) {
            return Err(GraceError::LinkInvalid);
        }
        self.set_link(id, link);
        Ok(())
    }

    /// Legato when possible, else slide, else dashed.
    pub fn default_grace_link(&self, id: u64) -> LinkType {
        let valid = self.valid_links(id);
        DEFAULT_LINKS.into_iter().find(|k| valid.contains(k)).unwrap_or(LinkType::Dashed)
    }

    /// Keeps the current link while it stays valid and still leads into the right note, otherwise
    /// takes the default.
    fn refresh_grace_link(&mut self, id: u64) {
        let stale = self.outgoing(id).is_some_and(|(to, _)| Some(to) != self.grace_target(id));
        if stale {
            self.unlink(id);
        }
        if stale || !self.valid_links(id).contains(&self.grace_link(id)) {
            let _ = self.set_grace_link(id, self.default_grace_link(id));
        }
    }

    /// Turns `id`, which links to a main note, into an Acciaccatura of it: it keeps its start and end, the
    /// main note starts where it ends. The link keeps its type when still valid, else becomes legato,
    /// else is removed.
    pub fn note_to_grace(&mut self, id: u64) -> Result<LinkChange, GraceError> {
        let n = self.note(id).ok_or(GraceError::UnknownNote(id))?.clone();
        if n.grace_of.is_some() {
            return Err(GraceError::AlreadyGrace(id));
        }
        let (to, kind) = self.outgoing(id).ok_or(GraceError::NoOutgoing)?;
        if self.notes.iter().any(|o| o.grace().is_some_and(|g| g.main == id)) {
            return Err(GraceError::HasGraces);
        }
        if self.incoming(id).is_some() {
            return Err(GraceError::HasIncoming);
        }
        if n.technique.is_some_and(crate::model::Technique::blocks_links) {
            return Err(GraceError::Technique);
        }
        let main = self.note(to).ok_or(GraceError::UnknownNote(to))?;
        if main.grace_of.is_some() {
            return Err(GraceError::MainOfGrace);
        }
        let tempo = TempoMap::new(&self.measures);
        if tempo.pos_to_beats(n.end) > tempo.pos_to_beats(main.end) {
            return Err(GraceError::LongerThanMain);
        }
        self.unlink(id);
        for note in &mut self.notes {
            if note.id == id {
                note.grace_of = Some(GraceNote { main: to, kind: GraceKind::Acciaccatura, on_beat: false });
            } else if note.id == to {
                note.start = n.end;
            }
        }
        let valid = self.valid_links(id);
        let (link, change) = if valid.contains(&kind) {
            (Some(kind), LinkChange::Kept)
        } else if valid.contains(&LinkType::Legato) {
            (Some(LinkType::Legato), LinkChange::Legato)
        } else {
            (None, LinkChange::Removed)
        };
        if let Some(k) = link.filter(|&k| k != LinkType::Dashed) {
            self.set_link(id, k);
        }
        self.resolve_overlaps(&[id, to]);
        Ok(change)
    }

    /// The reverse of [`Self::note_to_grace`]: a grace note becomes a regular note again, keeping its start and end
    /// and its link (an implicit dashed connector disappears). On the beat it eats the start of its main note,
    /// which then starts where it ends.
    pub fn grace_to_note(&mut self, id: u64) -> Result<(), GraceError> {
        let n = self.grace_mut(id)?.clone();
        let g = n.grace().ok_or(GraceError::NotGrace(id))?;
        let main_end = self.note(g.main).ok_or(GraceError::UnknownNote(g.main))?.end;
        let tempo = TempoMap::new(&self.measures);
        let eats = g.kind == GraceKind::Appoggiatura;
        if eats && tempo.pos_to_beats(n.end) >= tempo.pos_to_beats(main_end) {
            return Err(GraceError::LongerThanMain);
        }
        // Grace notes of the group that led into this one lead into the next member now.
        let feeders: Vec<u64> = self.notes.iter().filter(|o| o.grace().is_some_and(|x| x.main == g.main) && self.outgoing(o.id).is_some_and(|l| l.0 == id)).map(|o| o.id).collect();
        for f in &feeders {
            self.unlink(*f);
        }
        for note in &mut self.notes {
            if note.id == id {
                note.grace_of = None;
            } else if note.id == g.main && eats {
                note.start = n.end;
            }
        }
        for f in feeders {
            self.refresh_grace_link(f);
        }
        self.resolve_overlaps(&[id, g.main]);
        Ok(())
    }

    /// Flips a grace note between before the beat (the main note starts where it ends) and on the beat
    /// (the main note starts where it starts). The grace note never moves, only the main note's start.
    pub fn flip_grace_timing(&mut self, id: u64) -> Result<GraceKind, GraceError> {
        let n = self.grace_mut(id)?.clone();
        let g = n.grace().ok_or(GraceError::NotGrace(id))?;
        let main_end = self.note(g.main).ok_or(GraceError::UnknownNote(g.main))?.end;
        let (kind, start) = match g.kind {
            GraceKind::Acciaccatura => (GraceKind::Appoggiatura, n.start),
            GraceKind::Appoggiatura => (GraceKind::Acciaccatura, n.end),
            _ => return Err(GraceError::NotGrace(id)),
        };
        let tempo = TempoMap::new(&self.measures);
        if tempo.pos_to_beats(start) >= tempo.pos_to_beats(main_end) {
            return Err(GraceError::LongerThanMain);
        }
        for note in &mut self.notes {
            if note.id == id {
                note.grace_of = Some(GraceNote { main: g.main, kind, on_beat: false });
            } else if note.id == g.main {
                note.start = start;
            }
        }
        self.refresh_grace_link(id);
        self.resolve_overlaps(&[id, g.main]);
        Ok(kind)
    }

    fn grace_mut(&mut self, id: u64) -> Result<&mut Note, GraceError> {
        let note = self.note_mut(id).ok_or(GraceError::UnknownNote(id))?;
        if note.grace().is_none() {
            return Err(GraceError::NotGrace(id));
        }
        Ok(note)
    }

    /// Hammer-on or pull-off from `from` to `to`; `kind = None` infers it from the pitch direction.
    /// Notes assigned to different strings give `NeedsSameString` with the destination's placements
    /// on the source's string.
    pub fn link_legato(&mut self, from: u64, to: u64, kind: Option<Legato>) -> Result<Legato, LegatoError> {
        self.can_link(from, to, crate::links::LinkType::Legato)?;
        let (a, b) = (self.note(from).ok_or(LinkError::UnknownNote(from))?, self.note(to).ok_or(LinkError::UnknownNote(to))?);
        let inferred = legato_kind(a, b);
        if kind.is_some_and(|k| k != inferred) {
            return Err(LegatoError::KindMismatch(kind.unwrap_or(inferred)));
        }
        if strings_differ(a, b) {
            let open = a.string_fret.and_then(|(s, _)| self.tuning.open_strings.get(usize::from(s)).map(|&o| (s, o)));
            let candidates: Vec<(u8, u8)> = open.and_then(|(s, o)| b.midi.checked_sub(o).filter(|f| (self.capo..=MAX_FRET).contains(f)).map(|f| (s, f))).into_iter().collect();
            // The source string cannot take the destination: writing the link moves the source instead.
            if !candidates.is_empty() {
                return Err(LegatoError::NeedsSameString { candidates });
            }
        }
        self.write_link(from, to, crate::links::LinkType::Legato);
        Ok(inferred)
    }

    /// Like `link_legato(from, to, None)`, but when the notes are on different strings the
    /// destination moves to its lowest-fret placement on the source's string and is locked there.
    pub fn force_legato(&mut self, from: u64, to: u64) -> Result<Legato, LegatoError> {
        match self.link_legato(from, to, None) {
            Err(LegatoError::NeedsSameString { candidates }) => {
                let placement = candidates.into_iter().min_by_key(|c| c.1);
                if let Some(note) = self.note_mut(to) {
                    note.string_fret = placement;
                    note.locked_fret = true;
                }
                self.link_legato(from, to, None)
            }
            other => other,
        }
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/core/grace.rs"]
mod tests;
