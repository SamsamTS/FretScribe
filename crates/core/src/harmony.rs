//! Chord and key values, their text form, and what the user entered about them.

use serde::{Deserialize, Serialize};

use crate::wire::{is_default, lenient_list};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quality {
    Maj,
    Min,
    Dom7,
    Maj7,
    Min7,
    Dim,
    Sus4,
    Aug,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chord {
    /// Pitch class, 0 = C.
    pub root: u8,
    pub quality: Quality,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    pub tonic: u8,
    #[serde(default, skip_serializing_if = "is_default")]
    pub minor: bool,
}

/// The first spelling of each quality is the one shown.
const SUFFIXES: [(Quality, &[&str]); 8] = [
    (Quality::Maj, &["", "maj"]),
    (Quality::Min, &["m", "min"]),
    (Quality::Dom7, &["7"]),
    (Quality::Maj7, &["maj7", "M7"]),
    (Quality::Min7, &["m7", "min7"]),
    (Quality::Dim, &["dim"]),
    (Quality::Sus4, &["sus4", "sus"]),
    (Quality::Aug, &["aug", "+"]),
];
/// The label of "no chord".
pub const NO_CHORD: &str = "N";

/// Chord name spelled with the key's sharps or flats.
pub fn chord_label(chord: Chord, key: Key) -> String {
    let suffix = SUFFIXES.iter().find(|s| s.0 == chord.quality).map_or("", |s| s.1[0]);
    format!("{}{suffix}", pitch_name(chord.root, key))
}

pub fn key_label(key: Key) -> String {
    format!("{} {}", pitch_name(key.tonic, key), if key.minor { "minor" } else { "major" })
}

fn pitch_name(pc: u8, key: Key) -> &'static str {
    const SHARP: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    const FLAT: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B"];
    let major = (key.tonic + if key.minor { 3 } else { 0 }) % 12;
    let names = if matches!(major, 1 | 3 | 5 | 8 | 10) { FLAT } else { SHARP };
    names[usize::from(pc % 12)]
}

/// The pitch class a text starts with, and the rest.
fn root(text: &str) -> Option<(u8, &str)> {
    let mut chars = text.chars();
    let base: i8 = match chars.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest = chars.as_str();
    let (shift, rest) = match rest.chars().next() {
        Some(c @ ('#' | '♯')) => (1, &rest[c.len_utf8()..]),
        Some(c @ ('b' | '♭')) => (-1, &rest[c.len_utf8()..]),
        _ => (0, rest),
    };
    Some(((base + shift).rem_euclid(12) as u8, rest))
}

/// `Some(None)` for "no chord", `None` for a text that is not a chord.
pub fn parse_chord(text: &str) -> Option<Option<Chord>> {
    let text = text.trim();
    if text.eq_ignore_ascii_case(NO_CHORD) {
        return Some(None);
    }
    let (root, suffix) = root(text)?;
    let quality = SUFFIXES.iter().find(|s| s.1.contains(&suffix.trim()))?.0;
    Some(Some(Chord { root, quality }))
}

/// "C", "C major", "A minor", "Am".
pub fn parse_key(text: &str) -> Option<Key> {
    let (tonic, mode) = root(text.trim())?;
    let minor = match mode.trim() {
        "" | "maj" | "major" => false,
        "m" | "min" | "minor" => true,
        _ => return None,
    };
    Some(Key { tonic, minor })
}

/// Only what the user entered is saved: analysed values are never stored. Times are seconds in the
/// source track's audio.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Harmony {
    /// Barlines the user placed.
    #[serde(default, deserialize_with = "lenient_list", skip_serializing_if = "is_default")]
    pub pins: Vec<f64>,
    /// Each applies to the beat that holds its time.
    #[serde(default, deserialize_with = "lenient_list", skip_serializing_if = "is_default")]
    pub chord_edits: Vec<(f64, String)>,
    /// Each applies to the measure that holds its time.
    #[serde(default, deserialize_with = "lenient_list", skip_serializing_if = "is_default")]
    pub key_edits: Vec<(f64, Key)>,
}

fn holds(span: (f64, f64), sec: f64) -> bool {
    (span.0..span.1).contains(&sec)
}

fn edit_in<T>(edits: &[(f64, T)], span: (f64, f64)) -> Option<&T> {
    edits.iter().rev().find(|e| holds(span, e.0)).map(|e| &e.1)
}

/// Replaces the edits inside `span`; the new one goes in its middle, so that it stays inside the unit
/// when a re-analysis shifts the unit's edges a little.
fn set_in<T>(edits: &mut Vec<(f64, T)>, span: (f64, f64), value: Option<T>) {
    edits.retain(|e| !holds(span, e.0));
    edits.extend(value.map(|v| ((span.0 + span.1) / 2.0, v)));
    edits.sort_by(|a, b| a.0.total_cmp(&b.0));
}

impl Harmony {
    /// Any text: a chord the app does not know is kept as typed.
    pub fn chord_edit(&self, span: (f64, f64)) -> Option<&str> {
        edit_in(&self.chord_edits, span).map(String::as_str)
    }

    pub fn key_edit(&self, span: (f64, f64)) -> Option<Key> {
        edit_in(&self.key_edits, span).copied()
    }

    /// `None` returns the unit to its analysed value.
    pub fn set_chord_edit(&mut self, span: (f64, f64), chord: Option<String>) {
        set_in(&mut self.chord_edits, span, chord);
    }

    pub fn set_key_edit(&mut self, span: (f64, f64), key: Option<Key>) {
        set_in(&mut self.key_edits, span, key);
    }

    /// Adds a point at `sec`, replacing those within `tolerance` of it or of `replaced`.
    pub fn pin(&mut self, sec: f64, replaced: Option<f64>, tolerance: f64) {
        self.pins.retain(|p| [Some(sec), replaced].into_iter().flatten().all(|at| (p - at).abs() > tolerance));
        self.pins.push(sec);
        self.pins.sort_by(f64::total_cmp);
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/core/harmony.rs"]
mod tests;
