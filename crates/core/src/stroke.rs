//! Brush strokes: a chord played as a quick strum, kept as a chain of grace-kind notes (`StrokeDown`,
//! `StrokeUp`) attached to the last note played. Stored times are the sounding times.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use thiserror::Error;

use crate::links::MAX_FRET;
use crate::model::{GraceKind, GraceNote, Measure, Note, Project, Technique, TimePos, TICKS_PER_BEAT};
use crate::tempo::TempoMap;

/// Default stroke duration (first start to last start): a 16th note.
pub const STROKE_TICKS: i64 = TICKS_PER_BEAT / 4;
/// No note of a stroke is made shorter than this.
pub const MIN_STROKE_NOTE_TICKS: i64 = TICKS_PER_BEAT / 16;

#[derive(Clone, Debug, Error, PartialEq)]
pub enum StrokeError {
    #[error("a brush stroke needs at least two notes")]
    TooFew,
    #[error("the notes do not start together")]
    NotAligned,
    #[error("note {0} is a grace note")]
    Grace(u64),
    #[error("note {0} is a harmonic")]
    Technique(u64),
    #[error("note {0} is linked")]
    Linked(u64),
    #[error("two notes share a pitch")]
    SamePitch,
    #[error("a note would end too soon")]
    TooShort,
    #[error("note {0} is not in a brush stroke")]
    NotStroke(u64),
}

/// For every note of a stroke (main included): the chord onset and the stroke data; the onset is the first
/// note's start (on the beat) or the main note's (before it).
pub fn stroke_info(notes: &[Note], measures: &[Measure]) -> HashMap<u64, (TimePos, GraceNote)> {
    let map = TempoMap::new(measures);
    let mut groups: HashMap<u64, Vec<&Note>> = HashMap::new();
    for n in notes.iter().filter(|n| n.stroke().is_some()) {
        groups.entry(n.stroke().map_or(0, |g| g.main)).or_default().push(n);
    }
    let mut out = HashMap::new();
    for (main, members) in groups {
        let Some(m) = notes.iter().find(|n| n.id == main) else { continue };
        let g = members[0].stroke().unwrap_or(GraceNote { main, kind: GraceKind::StrokeDown, on_beat: false });
        let onset = if g.on_beat {
            members.iter().min_by_key(|n| map.pos_to_ticks(n.start)).map_or(m.start, |n| n.start)
        } else {
            m.start
        };
        out.extend(members.iter().map(|n| n.id).chain([main]).map(|id| (id, (onset, g))));
    }
    out
}

/// The notes as the notation sees them: every stroke is a plain chord at its onset, all ending with the last note.
pub fn collapse_strokes<'a>(notes: &'a [Note], measures: &[Measure]) -> Cow<'a, [Note]> {
    if !notes.iter().any(|n| n.stroke().is_some()) {
        return Cow::Borrowed(notes);
    }
    let info = stroke_info(notes, measures);
    let mut out = notes.to_vec();
    let ends: HashMap<u64, TimePos> = notes.iter().filter(|n| info.get(&n.id).is_some_and(|x| x.1.main == n.id)).map(|n| (n.id, n.end)).collect();
    for n in &mut out {
        if let Some((onset, g)) = info.get(&n.id) {
            n.start = *onset;
            n.end = ends.get(&g.main).copied().unwrap_or(n.end);
            n.grace_of = None;
        }
    }
    Cow::Owned(out)
}

impl Project {
    /// The notes of the stroke `id` belongs to (main included) in strum order, or `None`.
    pub fn stroke_group(&self, id: u64) -> Option<Vec<u64>> {
        let n = self.note(id)?;
        let main = n.stroke().map_or(id, |g| g.main);
        let mut ids: Vec<u64> = self.notes.iter().filter(|o| o.stroke().is_some_and(|g| g.main == main)).map(|o| o.id).collect();
        if ids.is_empty() {
            return None;
        }
        ids.push(main);
        let map = TempoMap::new(&self.measures);
        ids.sort_by_key(|&i| (self.note(i).and_then(|n| map.pos_to_ticks(n.start)), i == main));
        Some(ids)
    }

    /// Where the chord of `id` is notated: its own start, or for a stroke its chord onset.
    pub fn chord_onset(&self, id: u64) -> Option<TimePos> {
        let n = self.note(id)?;
        Some(stroke_info(&self.notes, &self.measures).get(&id).map_or(n.start, |x| x.0))
    }

    /// Makes a stroke of the selected notes, or flips the direction of the strokes among them
    /// (`dir = None`; a new stroke starts on the beat going down).
    pub fn stroke_selection(&mut self, ids: &[u64], dir: Option<GraceKind>) -> Result<(), StrokeError> {
        let mains: HashSet<u64> = ids.iter().filter_map(|&i| self.stroke_group(i)).map(|g| *g.last().unwrap_or(&0)).collect();
        if !mains.is_empty() {
            for main in mains {
                let g = self.stroke_group(main).ok_or(StrokeError::NotStroke(main))?;
                let cur = self.note(main).and_then(|_| self.note(g[0])).and_then(|n| n.stroke()).ok_or(StrokeError::NotStroke(main))?;
                let kind = dir.unwrap_or(if cur.kind == GraceKind::StrokeDown { GraceKind::StrokeUp } else { GraceKind::StrokeDown });
                let map = TempoMap::new(&self.measures);
                let t = |i: u64| self.note(i).and_then(|n| map.pos_to_ticks(n.start)).unwrap_or(0);
                let (first, last) = (t(g[0]), t(main));
                self.build_stroke(&g, kind, cur.on_beat, if cur.on_beat { first } else { last }, last - first, None)?;
                self.order_strings(&g);
            }
            return Ok(());
        }
        let ids: Vec<u64> = ids.iter().copied().collect::<HashSet<_>>().into_iter().collect();
        if ids.len() < 2 {
            return Err(StrokeError::TooFew);
        }
        let map = TempoMap::new(&self.measures);
        let mut midis = HashSet::new();
        let mut starts = HashSet::new();
        for &id in &ids {
            let n = self.note(id).ok_or(StrokeError::NotStroke(id))?;
            if n.grace_of.is_some() {
                return Err(StrokeError::Grace(id));
            }
            if matches!(n.technique, Some(Technique::Harmonic | Technique::PinchHarmonic)) {
                return Err(StrokeError::Technique(id));
            }
            if self.outgoing(id).is_some() || self.incoming(id).is_some() {
                return Err(StrokeError::Linked(id));
            }
            if !midis.insert(n.midi) {
                return Err(StrokeError::SamePitch);
            }
            starts.insert(map.pos_to_ticks(n.start).unwrap_or(0));
        }
        if starts.len() != 1 {
            return Err(StrokeError::NotAligned);
        }
        let b = starts.into_iter().next().unwrap_or(0);
        let lens: Vec<i64> = ids.iter().filter_map(|&i| self.note(i)).map(|n| map.pos_to_ticks(n.end).unwrap_or(0) - b).collect();
        let longest = lens.iter().copied().max().unwrap_or(0);
        let d = lens.iter().copied().min().unwrap_or(0).min(STROKE_TICKS).min(longest - MIN_STROKE_NOTE_TICKS);
        self.build_stroke(&ids, dir.filter(|k| k.is_stroke()).unwrap_or(GraceKind::StrokeDown), true, b, d, Some(b + longest))?;
        self.order_strings(&ids);
        Ok(())
    }

    /// Strumming goes through the strings in order, so the pitches must follow the order of the strings: the
    /// strings the chord uses are dealt out again by pitch (when every fret stays playable and unlocked).
    fn order_strings(&mut self, ids: &[u64]) {
        let open = |s: u8| self.tuning.open_strings.get(usize::from(s)).copied().unwrap_or(0);
        let mut placed: Vec<(u8, u8, u64)> = ids.iter().filter_map(|&i| self.note(i).filter(|n| !n.locked_fret).and_then(|n| Some((n.midi, n.string_fret?.0, i)))).collect();
        if placed.len() != ids.len() {
            return;
        }
        let mut strings: Vec<u8> = placed.iter().map(|p| p.1).collect();
        strings.sort_by_key(|&s| (open(s), s));
        placed.sort_by_key(|p| (p.0, p.2));
        let frets: Option<Vec<u8>> = placed.iter().zip(&strings).map(|(p, &s)| p.0.checked_sub(open(s)).filter(|f| (self.capo..=MAX_FRET).contains(f))).collect();
        let Some(frets) = frets else { return };
        for ((_, _, id), (&s, f)) in placed.iter().zip(strings.iter().zip(frets)) {
            if let Some(n) = self.notes.iter_mut().find(|n| n.id == *id) {
                n.string_fret = Some((s, f));
            }
        }
    }

    /// Resizing a stroke by its end: a note but the last changes the stroke's duration (the others' starts follow);
    /// the last note's end moves the end of every note.
    pub fn resize_stroke(&mut self, id: u64, end: TimePos) -> Result<(), StrokeError> {
        let g = self.stroke_group(id).ok_or(StrokeError::NotStroke(id))?;
        let main = *g.last().ok_or(StrokeError::NotStroke(id))?;
        let cur = self.note(g[0]).and_then(|n| n.stroke()).ok_or(StrokeError::NotStroke(id))?;
        let map = TempoMap::new(&self.measures);
        let t = |p: TimePos| map.pos_to_ticks(p).unwrap_or(0);
        let (first, last) = (t(self.note(g[0]).map_or(end, |n| n.start)), t(self.note(main).map_or(end, |n| n.start)));
        let common_end = self.note(main).map_or(0, |n| t(n.end));
        if id == main {
            if t(end) - last < MIN_STROKE_NOTE_TICKS {
                return Err(StrokeError::TooShort);
            }
            return self.build_stroke(&g, cur.kind, cur.on_beat, if cur.on_beat { first } else { last }, last - first, Some(t(end)));
        }
        let d = (t(end) - first).clamp(g.len() as i64 - 1, (common_end - first - MIN_STROKE_NOTE_TICKS).max(g.len() as i64 - 1));
        let b = if cur.on_beat { first } else { last };
        self.build_stroke(&g, cur.kind, cur.on_beat, b, d, Some(common_end))
    }

    /// Lays `ids` out as a stroke: `b` is the chord onset (ticks), `d` the wanted duration (capped).
    fn build_stroke(&mut self, ids: &[u64], kind: GraceKind, on_beat: bool, b: i64, d: i64, end: Option<i64>) -> Result<(), StrokeError> {
        let map = TempoMap::new(&self.measures);
        let mut order: Vec<(u8, u64, i64)> = ids
            .iter()
            .filter_map(|&i| self.note(i).map(|n| (n.midi, i, end.or_else(|| map.pos_to_ticks(n.end)).unwrap_or(0))))
            .collect();
        order.sort_by_key(|o| o.0);
        if kind == GraceKind::StrokeUp {
            order.reverse();
        }
        let k = order.len() as i64;
        let mut d = d;
        if on_beat {
            for (i, o) in order.iter().enumerate().skip(1) {
                d = d.min((o.2 - b - MIN_STROKE_NOTE_TICKS) * (k - 1) / i as i64);
            }
        }
        if d < k - 1 || order.iter().any(|o| o.2 - MIN_STROKE_NOTE_TICKS < b - if on_beat { 0 } else { d }) {
            return Err(StrokeError::TooShort);
        }
        let base = if on_beat { b } else { b - d };
        let main = order[k as usize - 1].1;
        for (i, &(_, id, _)) in order.iter().enumerate() {
            let start = map.ticks_to_pos(base + i as i64 * d / (k - 1));
            if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
                n.start = start;
                n.grace_of = (id != main).then_some(GraceNote { main, kind, on_beat });
                if let Some(e) = end {
                    n.end = map.ticks_to_pos(e);
                }
            }
        }
        self.resolve_overlaps(&order.iter().map(|o| o.1).collect::<Vec<_>>());
        Ok(())
    }

    /// Toggles `on_beat`, shifting the whole stroke by its duration so the chord onset stays.
    pub fn flip_stroke_timing(&mut self, id: u64) -> Result<bool, StrokeError> {
        let g = self.stroke_group(id).ok_or(StrokeError::NotStroke(id))?;
        let cur = self.note(g[0]).and_then(|n| n.stroke()).ok_or(StrokeError::NotStroke(id))?;
        let map = TempoMap::new(&self.measures);
        let t = |i: u64| self.note(i).and_then(|n| map.pos_to_ticks(n.start)).unwrap_or(0);
        let d = t(cur.main) - t(g[0]);
        let shift = if cur.on_beat { -d } else { d };
        let ends: Vec<i64> = g.iter().map(|&i| self.note(i).and_then(|n| map.pos_to_ticks(n.end)).unwrap_or(0)).collect();
        if g.iter().zip(&ends).any(|(&i, &e)| e - (t(i) + shift) < MIN_STROKE_NOTE_TICKS) {
            return Err(StrokeError::TooShort);
        }
        let starts: HashMap<u64, TimePos> = g.iter().map(|&i| (i, map.ticks_to_pos(t(i) + shift))).collect();
        for n in &mut self.notes {
            if let Some(&s) = starts.get(&n.id) {
                n.start = s;
                if let Some(x) = &mut n.grace_of {
                    x.on_beat = !cur.on_beat;
                }
            }
        }
        self.resolve_overlaps(&g);
        Ok(!cur.on_beat)
    }

    /// Back to a plain chord at its onset.
    pub fn unstroke(&mut self, id: u64) -> Result<(), StrokeError> {
        let g = self.stroke_group(id).ok_or(StrokeError::NotStroke(id))?;
        let onset = self.chord_onset(id).ok_or(StrokeError::NotStroke(id))?;
        for n in self.notes.iter_mut().filter(|n| g.contains(&n.id)) {
            n.start = onset;
            n.grace_of = None;
        }
        self.resolve_overlaps(&g);
        Ok(())
    }

    /// After removals: a stroke whose main note is gone is re-mained on the note playing last; one left
    /// with a single note dissolves.
    pub(crate) fn repair_strokes(&mut self) {
        let map = TempoMap::new(&self.measures);
        let ids: HashSet<u64> = self.notes.iter().map(|n| n.id).collect();
        let mut groups: HashMap<u64, Vec<u64>> = HashMap::new();
        for n in &self.notes {
            if let Some(g) = n.stroke() {
                groups.entry(g.main).or_default().push(n.id);
            }
        }
        for (main, members) in groups {
            if ids.contains(&main) {
                continue;
            }
            let new_main = members.iter().copied().max_by_key(|&i| self.note(i).and_then(|n| map.pos_to_ticks(n.start)));
            for n in self.notes.iter_mut().filter(|n| members.contains(&n.id)) {
                n.grace_of = match (n.grace_of, new_main) {
                    (Some(g), Some(m)) if members.len() > 1 && n.id != m => Some(GraceNote { main: m, ..g }),
                    _ => None,
                };
            }
        }
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/core/stroke.rs"]
mod tests;
