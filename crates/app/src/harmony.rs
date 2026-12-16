//! What the app gives the harmony analysis and takes from it. The measure analysis reads and writes
//! times on the shared timeline, everything saved or analysed is in the source track's audio time.

use fretscribe_analysis::harmony::{BeatHarmony, HarmonyOptions, HarmonyResult, MeterHint, TempoHint};
use fretscribe_core::{measures_from_downbeats, BeatKind, Measure, PitchRef, Project, TempoMap, TimeSignature};

pub const KEY_WINDOW_BEATS: u32 = 16;
/// A barline dragged or placed this close to a point replaces it.
pub const POINT_TOLERANCE_SEC: f64 = 0.05;

/// Measured tempos this close (relative) to each other count as one tempo.
const TEMPO_GROUP: f64 = 0.05;

/// The measures of an analysis: one per downbeat, at the measured barlines, with the tempos a musician would
/// give them (`snap_tempos`). `None` when it found fewer than two.
pub fn grid_of(result: &HarmonyResult, meter: Option<TimeSignature>, offset_sec: f64, hint: TempoHint) -> Option<Vec<Measure>> {
    let sig = meter.or_else(|| result.meter.first().map(|m| m.sig))?;
    let starts: Vec<f64> = result.downbeats.iter().map(|d| d.time_sec + offset_sec).collect();
    let mut measures = measures_from_downbeats(&starts, sig, &mut 1);
    snap_tempos(&mut measures, if let TempoHint::Steady(bpm) = hint { Some(bpm) } else { None });
    (!measures.is_empty()).then_some(measures)
}

/// Gives each run of consecutive measures whose measured tempos are within `TEMPO_GROUP` of its first one a single
/// tempo: the song's `steady` one when the run is close to it, else the run's median rounded to a whole BPM.
/// The barlines stay where they were measured: a measure that no longer starts where its predecessor's tempo
/// says is anchored, so tempo edits do not move it.
fn snap_tempos(measures: &mut [Measure], steady: Option<f64>) {
    let close = |a: f64, b: f64| (a - b).abs() <= TEMPO_GROUP * a;
    let measured: Vec<f64> = measures.iter().map(|m| m.tempo_bpm).collect();
    let mut from = 0;
    while from < measured.len() {
        let to = from + measured[from..].iter().take_while(|&&t| close(measured[from], t)).count();
        let tempo = steady.filter(|&b| close(b, measured[from])).unwrap_or_else(|| {
            let mut run = measured[from..to].to_vec();
            run.sort_by(f64::total_cmp);
            run[run.len() / 2].round()
        });
        measures[from..to].iter_mut().for_each(|m| m.tempo_bpm = tempo);
        from = to;
    }
    for j in 1..measures.len() {
        let prev = &measures[j - 1];
        measures[j].anchored = (measures[j].start_sec - prev.start_sec - prev.nominal_duration_sec()).abs() > 1e-6;
    }
}

pub fn options(tempo: TempoHint, meter: Option<TimeSignature>, points: Vec<f64>, pitch_ref: PitchRef) -> HarmonyOptions {
    HarmonyOptions { tempo, meter: meter.map_or(MeterHint::Auto, MeterHint::Fixed), barlines: points, pitch_ref: Some(pitch_ref), ..HarmonyOptions::default() }
}

pub fn source_offset(project: &Project) -> f64 {
    project.track(project.source_track).map_or(0.0, |t| t.offset_sec)
}

/// The barlines the user knows, in audio time: the points, and both ends of each locked measure.
pub fn points(project: &Project) -> Vec<f64> {
    let offset = source_offset(project);
    let tempo = TempoMap::new(&project.measures);
    let locked = (0..tempo.len()).filter(|&i| tempo.measures()[i].locked).flat_map(|i| [tempo.measure_start_sec(i), tempo.grid_end_sec(i)]);
    let mut points: Vec<f64> = project.harmony.pins.iter().copied().chain(locked.map(|t| t - offset)).collect();
    points.sort_by(f64::total_cmp);
    points.dedup_by(|a, b| (*a - *b).abs() < POINT_TOLERANCE_SEC);
    points
}

/// Everything the chord and key analysis depends on: it runs again when this changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Units {
    pub source: u64,
    pub reference_hz: f32,
    /// Main beats within the audio, in audio time.
    pub beats: Vec<f64>,
    /// Indices of the beats that start a measure.
    pub bar_starts: Vec<usize>,
}

pub fn units(project: &Project, duration_sec: f64) -> Units {
    let offset = source_offset(project);
    let tempo = TempoMap::new(&project.measures);
    let mut units = Units { source: project.source_track, reference_hz: project.reference_hz, ..Units::default() };
    for i in 0..tempo.len() {
        let first = units.beats.len();
        let beats = tempo.beat_lines(i).into_iter().filter(|l| l.kind != BeatKind::Subdivision);
        units.beats.extend(beats.map(|l| l.time_sec - offset).filter(|t| (0.0..duration_sec).contains(t)));
        if units.beats.len() > first {
            units.bar_starts.push(first);
        }
    }
    units
}

/// The chords and keys of the units they were computed on.
pub struct Analysed {
    pub units: Units,
    pub beats: Vec<BeatHarmony>,
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/app/harmony.rs"]
mod tests;
