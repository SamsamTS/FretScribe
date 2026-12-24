//! Audio decoding and multi-track playback for FretScribe.

mod decode;
mod engine;
mod error;
mod focus;
#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/audio/focus_tests.rs"]
mod focus_tests;
mod metadata;
#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/audio/mixer_tests.rs"]
mod mixer_tests;
mod player;
mod ramp;
mod resample;
pub mod sound;
mod stretch;
mod synth;
#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/audio/testutil.rs"]
mod testutil;
pub mod wav;

pub use decode::{decode_file, DecodedAudio};
pub use engine::{SpeedMode, MAX_SPEED, MIN_SPEED};
pub use error::{AudioError, Result};
pub use focus::{focus_band, FocusBand};
pub use metadata::{read_tags, Tags};
pub use player::{Player, PreparedTrack};
pub use resample::PreparedAudio;
pub use sound::{instrument_names, SoundSet};
pub use synth::NoteSynth;
