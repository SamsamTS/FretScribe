use std::fmt;
use std::fs::File;
use std::io::ErrorKind;
use std::path::Path;

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream, ReadOnlySource};
use symphonia::core::meta::MetadataOptions;

use crate::error::{AudioError, Result};

#[derive(Clone)]
pub struct DecodedAudio {
    pub sample_rate: u32,
    pub channels: u16,
    /// Channel average, for analysis.
    pub mono: Vec<f32>,
    /// Original channel layout, for playback.
    pub interleaved: Vec<f32>,
    pub duration_sec: f64,
}

impl fmt::Debug for DecodedAudio {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DecodedAudio")
            .field("sample_rate", &self.sample_rate)
            .field("channels", &self.channels)
            .field("frames", &self.mono.len())
            .field("duration_sec", &self.duration_sec)
            .finish()
    }
}

impl DecodedAudio {
    pub fn from_interleaved(sample_rate: u32, channels: u16, interleaved: Vec<f32>) -> Result<Self> {
        if sample_rate == 0 || channels == 0 {
            return Err(AudioError::Unsupported(format!(
                "{sample_rate} Hz, {channels} channel(s)"
            )));
        }
        let width = usize::from(channels);
        let frames = interleaved.len() / width;
        if frames == 0 {
            return Err(AudioError::Empty);
        }
        let mut interleaved = interleaved;
        interleaved.truncate(frames * width);
        let mono = interleaved
            .chunks_exact(width)
            .map(|frame| frame.iter().sum::<f32>() / f32::from(channels))
            .collect();
        Ok(Self {
            sample_rate,
            channels,
            mono,
            interleaved,
            duration_sec: frames as f64 / f64::from(sample_rate),
        })
    }

    pub fn frames(&self) -> usize {
        self.mono.len()
    }
}

/// Opens `path` and finds its container format.
pub(crate) fn open_format(path: &Path) -> Result<Box<dyn FormatReader>> {
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probe = |source: Box<dyn MediaSource>| {
        symphonia::default::get_probe().probe(
            &hint,
            MediaSourceStream::new(source, Default::default()),
            FormatOptions::default(),
            MetadataOptions::default(),
        )
    };
    match probe(Box::new(File::open(path)?)) {
        // Symphonia 0.6 looks for chunks after the audio of an AIFF file, which a truncated one
        // cannot provide. Without seeking it stops at the audio.
        Err(SymphoniaError::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => {
            Ok(probe(Box::new(ReadOnlySource::new(File::open(path)?)))?)
        }
        result => Ok(result?),
    }
}

pub fn decode_file(path: impl AsRef<Path>) -> Result<DecodedAudio> {
    // The decoder trims encoder delay and padding by default (gapless).
    let mut format = open_format(path.as_ref())?;

    let track = format
        .first_track_known_codec(TrackType::Audio)
        .ok_or(AudioError::NoAudioTrack)?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .ok_or(AudioError::NoAudioTrack)?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())?;

    let mut layout: Option<(u32, u16)> = None;
    let mut samples: Vec<f32> = Vec::new();

    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) | Err(SymphoniaError::ResetRequired) => break,
            // A truncated file: keep what was read.
            Err(SymphoniaError::IoError(e)) if e.kind() == ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.into()),
        };
        if packet.track_id != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(SymphoniaError::DecodeError(reason)) => {
                log::warn!("skipping undecodable packet: {reason}");
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        let spec = decoded.spec();
        let found = (spec.rate(), u16::try_from(spec.channels().count()).unwrap_or(u16::MAX));
        match layout {
            None => layout = Some(found),
            Some(expected) if expected != found => {
                return Err(AudioError::Unsupported(
                    "the stream changes sample rate or channel count".to_owned(),
                ));
            }
            Some(_) => {}
        }
        let start = samples.len();
        samples.resize(start + decoded.samples_interleaved(), 0.0);
        decoded.copy_to_slice_interleaved(&mut samples[start..]);
    }

    let (sample_rate, channels) = layout.ok_or(AudioError::Empty)?;
    DecodedAudio::from_interleaved(sample_rate, channels, samples)
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/audio/decode.rs"]
pub(crate) mod tests;
