//! Note-aware grid edits.
//!
//! Every edit runs as a transaction (a failure leaves the project untouched) and returns a
//! `ProjectEdit` that can be undone and redone. After the grid changes, each note time is resolved
//! according to the `NotePolicy`: `FollowGrid` keeps its `TimePos`, `KeepAudioPosition` keeps its
//! seconds. A time whose measure no longer exists is always re-resolved by seconds.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::tempo::EPS;
use crate::delta::{Delta, Snapshot};
use crate::error::{CoreError, EditError, UndoError};
use crate::measures::{self, valid_tempo, Propagation};
use crate::model::{Measure, Project, Technique, TimePos, TimeSignature, MAX_BPM, MIN_BPM};
use crate::pitch::PitchRef;
use crate::tempo::TempoMap;
use crate::wire::is_default;

const MIN_MEASURE_SEC: f64 = 1e-3;
/// Barlines this close are the same one, across a re-analysis.
const SAME_BARLINE_SEC: f64 = 0.02;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotePolicy {
    #[default]
    FollowGrid,
    KeepAudioPosition,
}

impl NotePolicy {
    pub fn inverted(self) -> Self {
        match self {
            Self::FollowGrid => Self::KeepAudioPosition,
            Self::KeepAudioPosition => Self::FollowGrid,
        }
    }
}

/// An undoable change, stored as a delta (see `delta`). `weight` is the number of user-visible steps
/// it covers (more than 1 once old history has been thinned).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectEdit {
    label: String,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    weight: usize,
    #[serde(default, skip_serializing_if = "is_default")]
    delta: Delta,
}

fn one() -> usize {
    1
}

fn is_one(weight: &usize) -> bool {
    *weight == 1
}

impl ProjectEdit {
    pub(crate) fn new(label: &str, delta: Delta) -> Self {
        Self {
            label: label.to_owned(),
            weight: 1,
            delta,
        }
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn weight(&self) -> usize {
        self.weight
    }

    /// One edit that undoes `self` and `later` together; the weight stays that of `self`.
    pub fn merge(self, later: ProjectEdit) -> ProjectEdit {
        let weight = self.weight;
        self.merge_weighted(later, weight)
    }

    pub(crate) fn merge_weighted(self, later: ProjectEdit, weight: usize) -> ProjectEdit {
        ProjectEdit {
            label: later.label,
            weight,
            delta: self.delta.compose(later.delta),
        }
    }

    pub fn try_undo(&self, project: &mut Project) -> Result<(), UndoError> {
        self.delta.apply(project, true)
    }

    pub fn try_redo(&self, project: &mut Project) -> Result<(), UndoError> {
        self.delta.apply(project, false)
    }

    /// Applies nothing if the project diverged from the history; use `try_undo` to learn about it.
    pub fn undo(&self, project: &mut Project) {
        let _ = self.try_undo(project);
    }

    pub fn redo(&self, project: &mut Project) {
        let _ = self.try_redo(project);
    }
}

/// Where the recording says a measure ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeasureFit {
    pub end_sec: f64,
    pub confidence: f32,
}

fn fitted_end(fits: &[Option<MeasureFit>], index: usize) -> Option<f64> {
    fits.get(index).copied().flatten().map(|f| f.end_sec)
}

/// The tempo that makes `m` end at `end_sec`.
fn tempo_spanning(m: &Measure, end_sec: f64) -> Result<f64, EditError> {
    let span = end_sec - m.start_sec;
    if span < MIN_MEASURE_SEC {
        return Err(EditError::InvalidTime(end_sec));
    }
    let bpm = m.time_sig.beats() * 60.0 / span;
    valid_tempo(bpm).then_some(bpm).ok_or(EditError::InvalidTempo(bpm))
}

/// Moves the ending barline of the measures in `range` to `end(index, measure)`, in order. Stored tempos
/// and later barlines stay; a barline touching a locked measure and the grid's end do not move.
fn move_ends(measures: &mut [Measure], range: std::ops::Range<usize>, end: impl Fn(usize, &Measure) -> Option<f64>) -> Result<(), EditError> {
    let mut moved = Vec::new();
    for i in range {
        if i + 1 >= measures.len() || measures[i].locked || measures[i + 1].locked {
            continue;
        }
        let Some(sec) = end(i, &measures[i]) else { continue };
        if !sec.is_finite() {
            return Err(EditError::InvalidTime(sec));
        }
        measures[i + 1].start_sec = sec;
        measures[i + 1].anchored = true;
        moved.push(i);
    }
    for &i in &moved {
        for j in i..=i + 1 {
            if let Some(next_start) = measures.get(j + 1).map(|m| m.start_sec) {
                tempo_spanning(&measures[j], next_start)?;
            }
        }
        // A follower that no longer matches its predecessor's tempo must be pinned to stay put.
        if let [_, prev, follower, ..] = &mut measures[i..] {
            follower.anchored |= (follower.start_sec - prev.start_sec - prev.nominal_duration_sec()).abs() > EPS;
        }
    }
    Ok(())
}

/// Splitting and merging would break a copy, its source or a repeat mark.
fn check_plain(measures: &[Measure], index: usize) -> Result<(), EditError> {
    let m = &measures[index];
    let repeated = m.repeat_of.is_some() || m.repeat_start || m.repeat_end.is_some() || measures.iter().any(|c| c.repeat_of == Some(m.id));
    if repeated {
        Err(EditError::CopyMeasure)
    } else {
        Ok(())
    }
}

fn resolve(map: &TempoMap, pos: TimePos, old_sec: f64, policy: NotePolicy) -> TimePos {
    let unchanged = match policy {
        NotePolicy::FollowGrid => map.index_of(pos.measure).is_some(),
        NotePolicy::KeepAudioPosition => map
            .try_pos_to_sec(pos)
            .is_some_and(|sec| (sec - old_sec).abs() < EPS),
    };
    if unchanged {
        map.normalise(pos)
    } else {
        map.sec_to_pos(old_sec)
    }
}

impl Project {
    /// Runs `f` as one undoable edit; an error leaves the project untouched.
    /// Like `edit_notes` for operations with their own error and result types.
    pub fn try_edit<T, E>(
        &mut self,
        label: &str,
        f: impl FnOnce(&mut Project) -> Result<T, E>,
    ) -> Result<(ProjectEdit, T), E> {
        let before = Snapshot::capture(self);
        match f(self) {
            Ok(value) => Ok((self.finish(label, &before), value)),
            Err(e) => {
                before.restore(self);
                Err(e)
            }
        }
    }

    /// Runs `f` as one undoable edit; an error leaves the project untouched.
    pub fn edit_notes<F>(&mut self, label: &str, f: F) -> Result<ProjectEdit, EditError>
    where
        F: FnOnce(&mut Project) -> Result<(), EditError>,
    {
        self.try_edit(label, f).map(|(edit, ())| edit)
    }

    pub(crate) fn transact_infallible(
        &mut self,
        label: &str,
        f: impl FnOnce(&mut Project),
    ) -> ProjectEdit {
        let before = Snapshot::capture(self);
        f(self);
        self.finish(label, &before)
    }

    fn finish(&self, label: &str, before: &Snapshot) -> ProjectEdit {
        let edit = ProjectEdit::new(label, Delta::diff(before, self));
        #[cfg(all(test, dev_tests))]
        tests::check_undo_redo(self, &edit, before, label);
        edit
    }

    /// Changes the reference pitch (A4); notes keep their pitch numbers.
    pub fn set_reference(&mut self, hz: f32) -> Result<ProjectEdit, CoreError> {
        PitchRef::new(hz)?;
        Ok(self.transact_infallible("Set reference pitch", |p| p.reference_hz = hz))
    }

    fn rebase_notes<F>(&mut self, policy: NotePolicy, f: F) -> Result<(), EditError>
    where
        F: FnOnce(&mut Project) -> Result<(), EditError>,
    {
        let old_times = self.note_times();
        f(self)?;
        let map = TempoMap::new(&self.measures);
        for note in &mut self.notes {
            if let (Some(start), Some(end)) =
                (old_times.start_sec(note.id), old_times.end_sec(note.id))
            {
                note.start = resolve(&map, note.start, start, policy);
                note.end = resolve(&map, note.end, end, policy);
            }
        }
        Ok(())
    }

    fn grid_edit<F>(
        &mut self,
        label: &str,
        policy: NotePolicy,
        f: F,
    ) -> Result<ProjectEdit, EditError>
    where
        F: FnOnce(&mut Project) -> Result<(), EditError>,
    {
        self.edit_notes(label, |p| p.rebase_notes(policy, f))
    }

    /// Sets let ring on measure `index`; `propagate` extends it to the contiguous following measures that had
    /// the same old value. Not a grid edit: no note moves.
    pub fn set_let_ring(&mut self, index: usize, on: bool, propagate: bool) -> Result<ProjectEdit, EditError> {
        self.edit_notes("Let ring", |p| {
            measures::set_flag(&mut p.measures, index, propagate, |m| m.let_ring, |m| m.let_ring = on).map(drop)
        })
    }

    /// Not a grid edit: `anchored` is untouched (see `Measure::is_anchored`).
    pub fn set_locked(&mut self, index: usize, on: bool, propagate: bool) -> Result<ProjectEdit, EditError> {
        self.edit_notes("Lock measure", |p| {
            measures::set_flag(&mut p.measures, index, propagate, |m| m.locked, |m| m.locked = on).map(drop)
        })
    }

    pub fn set_tempo_scoped(
        &mut self,
        index: usize,
        new_bpm: f64,
        propagation: Propagation,
        policy: NotePolicy,
    ) -> Result<ProjectEdit, EditError> {
        self.grid_edit("Set tempo", policy, |p| {
            measures::set_tempo_scoped(&mut p.measures, index, new_bpm, propagation).map(drop)
        })
    }

    pub fn set_time_sig_scoped(
        &mut self,
        index: usize,
        new_sig: TimeSignature,
        propagation: Propagation,
        policy: NotePolicy,
    ) -> Result<ProjectEdit, EditError> {
        self.grid_edit("Set time signature", policy, |p| {
            measures::set_time_sig_scoped(&mut p.measures, index, new_sig, propagation).map(drop)
        })
    }

    /// Moves the barline that starts measure `index`, anchoring it. The previous measure is refitted to
    /// end there. Alone, the measure is refitted to keep its end; with `ripple` the following measures
    /// move along, keeping their durations, up to a locked one (the measure before it is refitted).
    pub fn move_measure_start(
        &mut self,
        index: usize,
        new_start_sec: f64,
        ripple: bool,
        policy: NotePolicy,
    ) -> Result<ProjectEdit, EditError> {
        self.grid_edit("Move barline", policy, |p| {
            measures::check_index(&p.measures, index)?;
            measures::check_unlocked(&p.measures, index)?;
            if index > 0 {
                measures::check_unlocked(&p.measures, index - 1)?;
            }
            if !new_start_sec.is_finite() {
                return Err(EditError::InvalidTime(new_start_sec));
            }
            if index > 0 {
                let prev = &p.measures[index - 1];
                p.measures[index - 1].tempo_bpm = tempo_spanning(prev, new_start_sec)?;
            }
            let shift = new_start_sec - p.measures[index].start_sec;
            p.measures[index].start_sec = new_start_sec;
            p.measures[index].anchored = true;
            let len = p.measures.len();
            // The first measure that stays where it is.
            let stop = if ripple { (index + 1..len).find(|&j| p.measures[j].locked).unwrap_or(len) } else { index + 1 };
            p.measures[index + 1..stop].iter_mut().for_each(|m| m.start_sec += shift);
            if let Some(end) = p.measures.get(stop).map(|m| m.start_sec) {
                let last = &p.measures[stop - 1];
                p.measures[stop - 1].tempo_bpm = tempo_spanning(last, end)?;
            }
            Ok(())
        })
    }

    /// Replaces the whole grid and pads it to the audio, as one edit. A new measure is the old one at its
    /// middle (same id, so notes that follow the grid stay in it, at the same beat) and takes its let ring,
    /// and the lock of one that starts where it does; a second one in the same old measure gets a fresh id.
    pub fn replace_measures(&mut self, mut new: Vec<Measure>, audio_len_sec: f64, policy: NotePolicy) -> Result<ProjectEdit, EditError> {
        self.grid_edit("Analyse measures", policy, |p| {
            if new.is_empty() {
                return Err(EditError::NoGrid);
            }
            let old = TempoMap::new(&p.measures);
            let mut taken = HashSet::new();
            for m in &mut new {
                let middle = m.start_sec + m.nominal_duration_sec() / 2.0;
                let same_id = (!old.is_empty()).then(|| &old.measures()[old.sec_to_beat_position(middle).0]).inspect(|o| m.let_ring = o.let_ring).filter(|o| taken.insert(o.id)).map(|o| o.id);
                if let Some(same) = old.measures().iter().find(|o| (o.start_sec - m.start_sec).abs() < SAME_BARLINE_SEC) {
                    m.locked = same.locked;
                }
                m.id = same_id.unwrap_or_else(|| p.fresh_measure_id());
                if let Some(o) = same_id.and_then(|id| old.measures().iter().find(|o| o.id == id)) {
                    (m.repeat_start, m.repeat_end, m.repeat_of, m.repeat_pass) = (o.repeat_start, o.repeat_end, o.repeat_of, o.repeat_pass);
                }
            }
            let kept: HashSet<u64> = new.iter().map(|m| m.id).collect();
            for m in &mut new {
                m.repeat_of = m.repeat_of.filter(|id| kept.contains(id));
            }
            p.measures = new;
            let mut next = p.next_measure_id;
            measures::cover_audio(&mut p.measures, audio_len_sec, &mut next, |_| false);
            p.next_measure_id = next;
            Ok(())
        })
    }

    /// Moves every measure's end to its entry in `fits` (indexed by measure). Locked measures keep start,
    /// tempo and signature. The app passes the toolbar's note policy (`UiState::note_policy`).
    pub fn auto_fit(&mut self, fits: &[Option<MeasureFit>], policy: NotePolicy) -> Result<ProjectEdit, EditError> {
        self.grid_edit("Align to onsets", policy, |p| {
            let len = p.measures.len();
            move_ends(&mut p.measures, 0..len, |i, _| fitted_end(fits, i))
        })
    }

    /// How many leading measures are only padding: the audio covers each by no more than a beat and no
    /// note is on it. They are not numbered, shown or exported; the next measure is measure 1.
    pub fn ignored_head(&self) -> usize {
        let noted: HashSet<u64> = self.notes.iter().flat_map(|n| [n.start.measure, n.end.measure]).collect();
        let map = TempoMap::new(&self.measures);
        (0..self.measures.len().saturating_sub(1))
            .take_while(|&i| {
                let m = &self.measures[i];
                let covered = map.grid_end_sec(i) - m.start_sec.max(0.0);
                covered <= 60.0 / m.tempo_bpm && !noted.contains(&m.id)
            })
            .count()
    }

    /// Adds or removes measures at both ends so the grid covers the audio; `None` when it already does.
    pub fn cover_audio(&mut self, audio_len_sec: f64) -> Option<ProjectEdit> {
        let mut used: HashSet<u64> = self.notes.iter().flat_map(|n| [n.start.measure, n.end.measure]).collect();
        used.extend(self.measures.iter().filter(|m| m.locked || m.repeat_start || m.repeat_pass > 0).map(|m| m.id));
        let (mut measures, mut next) = (self.measures.clone(), self.next_measure_id);
        if !measures::cover_audio(&mut measures, audio_len_sec, &mut next, |m| used.contains(&m.id)) {
            return None;
        }
        Some(self.transact_infallible("Cover audio with measures", |p| {
            p.measures = measures;
            p.next_measure_id = next;
            // A note placed before the old first measure now lies on one of the new ones.
            let map = TempoMap::new(&p.measures);
            for n in &mut p.notes {
                (n.start, n.end) = (map.normalise(n.start), map.normalise(n.end));
            }
        }))
    }

    /// Inserts a measure (tempo and signature of the previous one) at `index`; every later measure,
    /// anchored or not, moves later by its duration.
    pub fn insert_measure(
        &mut self,
        index: usize,
        policy: NotePolicy,
    ) -> Result<ProjectEdit, EditError> {
        self.grid_edit("Insert measure", policy, |p| {
            let inside = index.checked_sub(1).and_then(|prev| crate::repeat::section_of(&p.measures, prev)).is_some_and(|s| s.contains(index));
            p.insert_grid(index, None)?;
            if inside {
                p.measures[index].repeat_pass = p.measures[index - 1].repeat_pass;
            }
            Ok(())
        })
    }

    /// The grid half of an insertion: `sig` overrides the previous measure's.
    pub(crate) fn insert_grid(&mut self, index: usize, sig: Option<TimeSignature>) -> Result<(), EditError> {
        let len = self.measures.len();
        if len == 0 {
            return Err(EditError::NoGrid);
        }
        if index > len {
            return Err(EditError::MeasureOutOfRange { index, len });
        }
        let template = &self.measures[index.saturating_sub(1)];
        let (tempo_bpm, time_sig) = (template.tempo_bpm, sig.unwrap_or(template.time_sig));
        let start_sec = match self.measures.get(index) {
            Some(next) => next.start_sec,
            None => self.measures[len - 1].start_sec + self.measures[len - 1].nominal_duration_sec(),
        };
        let id = self.fresh_measure_id();
        let inserted = Measure::new(id, start_sec, tempo_bpm, time_sig);
        let shift = inserted.nominal_duration_sec();
        for m in &mut self.measures[index..] {
            m.start_sec += shift;
        }
        self.measures.insert(index, inserted);
        Ok(())
    }

    /// Notes starting in the measure are deleted with their grace notes, which requires
    /// `confirmed`. Notes only ending in it are cut at its position; later measures move earlier.
    pub fn delete_measure(
        &mut self,
        index: usize,
        policy: NotePolicy,
        confirmed: bool,
    ) -> Result<ProjectEdit, EditError> {
        self.edit_notes("Delete measure", |p| {
            measures::check_index(&p.measures, index)?;
            p.remove_in(index, policy, confirmed)
        })
    }

    pub(crate) fn remove_grid(&mut self, index: usize, confirmed: bool) -> Result<(), EditError> {
        self.remove_in(index, NotePolicy::FollowGrid, confirmed)
    }

    fn remove_in(&mut self, index: usize, policy: NotePolicy, confirmed: bool) -> Result<(), EditError> {
        let p = self;
        measures::check_unlocked(&p.measures, index)?;
        if p.measures.len() == 1 {
            return Err(EditError::LastMeasure);
        }
        crate::repeat::detach(p, index);
        let map = TempoMap::new(&p.measures);
        let id = p.measures[index].id;
        let starting_here: Vec<u64> = p
            .notes
            .iter()
            .filter(|n| map.normalise(n.start).measure == id)
            .map(|n| n.id)
            .collect();
        let doomed = p.with_grace_notes(&starting_here);
        if !doomed.is_empty() && !confirmed {
            return Err(EditError::NeedsConfirmation {
                notes: doomed.len(),
            });
        }

        let cut = match p.measures.get(index + 1) {
            Some(next) => TimePos::at(next.id, 0.0),
            None => TimePos::at(p.measures[index - 1].id, map.beats_in_measure(index - 1)),
        };
        for n in p.notes.iter_mut().filter(|n| !doomed.contains(&n.id)) {
            if map.normalise(n.end).measure == id {
                n.end = cut;
            }
        }
        p.remove_note_set(&doomed);

        p.rebase_notes(policy, |p| {
            let removed = &p.measures[index];
            let shift = match p.measures.get(index + 1) {
                Some(next) => next.start_sec - removed.start_sec,
                None => removed.nominal_duration_sec(),
            };
            for m in &mut p.measures[index + 1..] {
                m.start_sec -= shift;
            }
            p.measures.remove(index);
            Ok(())
        })
    }

    /// Splits at a quarter-note beat that is a whole number of the signature's units. Both halves
    /// keep the tempo; notes stay at the same time.
    pub fn split_measure(&mut self, index: usize, at_beat: f64) -> Result<ProjectEdit, EditError> {
        self.grid_edit("Split measure", NotePolicy::KeepAudioPosition, |p| {
            measures::check_index(&p.measures, index)?;
            measures::check_unlocked(&p.measures, index)?;
            check_plain(&p.measures, index)?;
            let map = TempoMap::new(&p.measures);
            let sig = p.measures[index].time_sig;
            let units = at_beat * f64::from(sig.denominator) / 4.0;
            let whole = units.round();
            let split_ok = at_beat.is_finite()
                && (units - whole).abs() < EPS
                && whole >= 1.0
                && whole < f64::from(sig.numerator);
            if !split_ok {
                return Err(EditError::InvalidSplit);
            }
            let first_numerator = whole as u8;

            let nominal = p.measures[index].tempo_bpm;
            let effective = map.effective_bpm(index);
            let tempo_bpm = if (effective - nominal).abs() < EPS {
                nominal
            } else {
                effective
            };
            let start_sec = p.measures[index].start_sec + at_beat * 60.0 / effective;

            p.measures[index].time_sig = TimeSignature::new(first_numerator, sig.denominator);
            p.measures[index].tempo_bpm = tempo_bpm;
            let id = p.fresh_measure_id();
            let second = Measure::new(
                id,
                start_sec,
                tempo_bpm,
                TimeSignature::new(sig.numerator - first_numerator, sig.denominator),
            );
            let first = &p.measures[index];
            let second = Measure { let_ring: first.let_ring, repeat_pass: first.repeat_pass, ..second };
            p.measures.insert(index + 1, second);
            Ok(())
        })
    }

    /// Merges `index` and `index + 1` into the first one (same denominator required); notes stay at
    /// the same time.
    pub fn merge_measures(&mut self, index: usize) -> Result<ProjectEdit, EditError> {
        self.grid_edit("Merge measures", NotePolicy::KeepAudioPosition, |p| {
            measures::check_index(&p.measures, index + 1)?;
            measures::check_unlocked(&p.measures, index)?;
            measures::check_unlocked(&p.measures, index + 1)?;
            check_plain(&p.measures, index)?;
            check_plain(&p.measures, index + 1)?;
            if p.measures[index].repeat_pass != p.measures[index + 1].repeat_pass {
                return Err(EditError::CopyMeasure);
            }
            let map = TempoMap::new(&p.measures);
            let (a, b) = (p.measures[index].time_sig, p.measures[index + 1].time_sig);
            if a.denominator != b.denominator {
                return Err(EditError::IncompatibleTimeSignatures);
            }
            let merged_sig = a
                .numerator
                .checked_add(b.numerator)
                .map(|n| TimeSignature::new(n, a.denominator))
                .filter(|s| s.is_valid())
                .ok_or(EditError::IncompatibleTimeSignatures)?;

            let total_sec = map.beats_in_measure(index) * 60.0 / map.effective_bpm(index)
                + map.beats_in_measure(index + 1) * 60.0 / map.effective_bpm(index + 1);
            let realised = merged_sig.beats() * 60.0 / total_sec;
            let nominal = p.measures[index].tempo_bpm;
            let tempo_bpm = if (realised - nominal).abs() < EPS {
                nominal
            } else {
                realised.clamp(MIN_BPM, MAX_BPM)
            };
            p.measures[index].time_sig = merged_sig;
            p.measures[index].tempo_bpm = tempo_bpm;
            p.measures.remove(index + 1);
            Ok(())
        })
    }

    pub(crate) fn with_grace_notes(&self, seeds: &[u64]) -> HashSet<u64> {
        let mut doomed: HashSet<u64> = seeds.iter().copied().collect();
        loop {
            let before = doomed.len();
            let graces: Vec<u64> = self
                .notes
                .iter()
                .filter(|n| n.grace().is_some_and(|g| doomed.contains(&g.main)))
                .map(|n| n.id)
                .collect();
            doomed.extend(graces);
            if doomed.len() == before {
                return doomed;
            }
        }
    }

    pub(crate) fn remove_note_set(&mut self, doomed: &HashSet<u64>) {
        self.notes.retain(|n| !doomed.contains(&n.id));
        for n in &mut self.notes {
            if n.link_to.is_some_and(|id| doomed.contains(&id)) {
                n.link_to = None;
                if n.technique.is_some_and(Technique::is_link) {
                    n.technique = None;
                }
            }
            if n.legato.is_some_and(|l| doomed.contains(&l.from)) {
                n.legato = None;
            }
        }
        self.repair_strokes();
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/core/edit.rs"]
mod tests;
