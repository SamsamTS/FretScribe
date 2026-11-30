use super::*;
use std::io::Write;
use crate::testutil::sine_frames;
use tempfile::tempdir;

fn sine_i16(freq: f64, rate: u32, frames: usize, amp: f32) -> Vec<i16> {
    sine_frames(freq, rate, frames, amp).iter().map(|v| (v * 32767.0).round() as i16).collect()
}

pub(crate) fn write(dir: &Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let path = dir.join(name);
    File::create(&path).unwrap().write_all(bytes).unwrap();
    path
}

#[test]
fn decodes_mono_wav() {
    let dir = tempdir().unwrap();
    let pcm = sine_i16(440.0, 44_100, 22_050, 0.5);
    let path = write(dir.path(), "mono.wav", &crate::wav::encode(44_100, 1, &pcm));
    let audio = decode_file(&path).unwrap();
    assert_eq!(audio.sample_rate, 44_100);
    assert_eq!(audio.channels, 1);
    assert_eq!(audio.frames(), 22_050);
    assert!((audio.duration_sec - 0.5).abs() < 1e-9);
    assert_eq!(audio.interleaved, audio.mono);
    for (decoded, &raw) in audio.mono.iter().zip(&pcm) {
        assert!((decoded - f32::from(raw) / 32768.0).abs() < 1e-3);
    }
}

#[test]
fn decodes_stereo_wav_and_mixes_down() {
    let dir = tempdir().unwrap();
    let frames = 4_800;
    let mut pcm = Vec::new();
    for i in 0..frames {
        pcm.push(16_384);
        pcm.push(if i % 2 == 0 { -16_384 } else { 0 });
    }
    let path = write(dir.path(), "stereo.wav", &crate::wav::encode(48_000, 2, &pcm));
    let audio = decode_file(&path).unwrap();
    assert_eq!((audio.sample_rate, audio.channels), (48_000, 2));
    assert_eq!(audio.frames(), frames);
    assert_eq!(audio.interleaved.len(), frames * 2);
    assert!((audio.duration_sec - 0.1).abs() < 1e-9);
    assert!((audio.interleaved[0] - 0.5).abs() < 1e-3);
    assert!((audio.interleaved[1] + 0.5).abs() < 1e-3);
    assert!(audio.mono[0].abs() < 1e-3);
    assert!((audio.mono[1] - 0.25).abs() < 1e-3);
}

#[test]
fn reports_missing_and_garbage_files() {
    let dir = tempdir().unwrap();
    assert!(matches!(
        decode_file(dir.path().join("nope.wav")),
        Err(AudioError::Io(_))
    ));
    let junk = write(dir.path(), "junk.mp3", &[7u8; 4096]);
    assert!(matches!(decode_file(&junk), Err(AudioError::Decode(_))));
    let empty = write(dir.path(), "empty.wav", &crate::wav::encode(44_100, 1, &[]));
    assert!(decode_file(&empty).is_err());
}

#[test]
fn from_interleaved_validates_layout() {
    assert!(DecodedAudio::from_interleaved(0, 1, vec![0.0]).is_err());
    assert!(DecodedAudio::from_interleaved(44_100, 0, vec![0.0]).is_err());
    assert!(matches!(
        DecodedAudio::from_interleaved(44_100, 2, vec![0.0]),
        Err(AudioError::Empty)
    ));
    let audio = DecodedAudio::from_interleaved(10, 2, vec![1.0, 3.0, 2.0, 2.0, 9.0]).unwrap();
    assert_eq!(audio.mono, [2.0, 2.0]);
    assert_eq!(audio.interleaved.len(), 4);
}

/// 0.1 s of mono silence with a burst at frame 2000:
/// `ffmpeg -f lavfi -i "aevalsrc=0.9*gte(n\,2000)*lt(n\,2016):s=44100:d=0.1" -map_metadata -1`
/// plus `-c:a libmp3lame -b:a 64k -id3v2_version 0` (`noxing.mp3`: also `-write_xing 0`),
/// `-c:a aac -b:a 64k` or `-c:a libvorbis -q:a 3`.
pub(crate) fn align_fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../dev/tests/fixtures/align")
        .join(name)
}

/// Saved projects hold times relative to the decoded audio: the start must never move.
#[test]
fn lossy_formats_keep_their_alignment() {
    for (name, frames, peak) in [
        ("lame.mp3", 4_410, 2_001),
        ("noxing.mp3", 5_760, 3_106),
        ("aac.m4a", 6_144, 3_025),
        // Symphonia 0.5 left the end padding of such a short stream in (4800 frames).
        ("vorbis.ogg", 4_410, 2_003),
    ] {
        let audio = decode_file(align_fixture(name)).unwrap();
        let loudest = (0..audio.frames())
            .max_by(|&a, &b| audio.mono[a].abs().total_cmp(&audio.mono[b].abs()))
            .unwrap();
        assert_eq!((audio.frames(), loudest), (frames, peak), "{name}");
    }
}

/// Mono 16-bit AIFF followed by another chunk.
fn aiff(pcm: &[i16]) -> Vec<u8> {
    let rate_44100 = [0x40, 0x0E, 0xAC, 0x44, 0, 0, 0, 0, 0, 0];
    let data: Vec<u8> = pcm.iter().flat_map(|s| s.to_be_bytes()).collect();
    let mut body = b"AIFFCOMM".to_vec();
    body.extend([&18u32.to_be_bytes()[..], &[0, 1], &(pcm.len() as u32).to_be_bytes()].concat());
    body.extend([&[0, 16][..], &rate_44100, b"SSND"].concat());
    body.extend((data.len() as u32 + 8).to_be_bytes());
    body.extend([&[0; 8][..], &data, b"NAME\0\0\0\x04Test"].concat());
    [&b"FORM"[..], &(body.len() as u32).to_be_bytes(), &body].concat()
}

#[test]
fn truncated_files_still_load() {
    let dir = tempdir().unwrap();
    let pcm = sine_i16(440.0, 44_100, 20_000, 0.5);
    let whole = aiff(&pcm);
    let audio = decode_file(write(dir.path(), "whole.aiff", &whole)).unwrap();
    assert_eq!(audio.frames(), pcm.len(), "the trailing chunk is not audio");

    for (name, bytes) in [
        ("cut.aiff", whole),
        ("cut.wav", crate::wav::encode(44_100, 1, &pcm)),
        ("cut.mp3", std::fs::read(align_fixture("lame.mp3")).unwrap()),
    ] {
        let cut = write(dir.path(), name, &bytes[..bytes.len() * 3 / 4]);
        let part = decode_file(&cut).unwrap_or_else(|e| panic!("{name}: {e}"));
        let full = decode_file(write(dir.path(), name, &bytes)).unwrap();
        assert!(part.frames() > 0 && part.frames() < full.frames(), "{name}");
        assert_eq!(part.mono, full.mono[..part.frames()], "{name}");
    }
}
