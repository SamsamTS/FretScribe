//! The one place that names strings: spectrogram readout, menus and the tab ruler all go through here.

use fretscribe_core::{pitch_class_name, Technique, Tuning};

pub fn string_label(tuning: &Tuning, string: u8) -> Option<String> {
    let string = usize::from(string);
    let strings = &tuning.open_strings;
    if string >= strings.len() {
        return None;
    }
    let top = strings.iter().rposition(|&m| Some(&m) == strings.iter().max())?;
    let base = |i: usize| {
        let name = pitch_class_name(strings[i]).to_owned();
        if i == top {
            name.to_lowercase()
        } else {
            name
        }
    };
    let label = base(string);
    let shared = (0..strings.len()).filter(|&i| base(i) == label).count() > 1;
    Some(if shared { format!("{label}{}", i32::from(strings[string] / 12) - 1) } else { label })
}

pub fn candidate_label(tuning: &Tuning, string: u8, fret: u8) -> Option<String> {
    Some(format!("{} {fret}", string_label(tuning, string)?))
}

/// Menu label of a placement of `midi`: natural harmonics as "E <12>", pinch as "E 5 (+12)", others as `candidate_label`.
pub fn placement_label(tuning: &Tuning, string: u8, fret: u8, midi: u8, technique: Option<Technique>) -> Option<String> {
    let name = string_label(tuning, string)?;
    let open = *tuning.open_strings.get(usize::from(string))?;
    Some(match technique {
        Some(Technique::Harmonic) => format!("{name} <{fret}>"),
        Some(Technique::PinchHarmonic) => format!("{name} {fret} (+{})", i16::from(midi) - i16::from(open) - i16::from(fret)),
        _ => format!("{name} {fret}"),
    })
}

#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/notation/tab/label.rs"]
mod tests;
