use super::*;
use rubato::Indexing;
use crate::testutil::sine_frames;

pub(crate) fn zero_crossing_freq(x: &[f32], rate: u32) -> f64 {
    let mut crossings = Vec::new();
    for i in 1..x.len() {
        if x[i - 1] < 0.0 && x[i] >= 0.0 {
            crossings.push(i as f64 - 1.0 + f64::from(-x[i - 1]) / f64::from(x[i] - x[i - 1]));
        }
    }
    let n = crossings.len() - 1;
    f64::from(rate) * n as f64 / (crossings[n] - crossings[0])
}

/// Chunk by chunk over a stereo copy, trimming the delay at the end: independent of the
/// whole-clip call and the in-place adapter of the product code.
fn reference_resample(audio: &DecodedAudio, to: u32) -> Vec<f32> {
    let width = usize::from(audio.channels);
    let right = width.min(2) - 1;
    let stereo: Vec<f32> = audio
        .interleaved
        .chunks_exact(width)
        .flat_map(|frame| [frame[0], frame[right]])
        .collect();
    let frames = audio.frames();
    let input = InterleavedSlice::new(&stereo, 2, frames).unwrap();
    let mut resampler = Fft::<f32>::new_custom(
        audio.sample_rate as usize,
        to as usize,
        CHUNK_FRAMES,
        2,
        2,
        WindowFunction::BlackmanHarris2,
        FixedSync::Input,
    )
    .unwrap();
    let delay = resampler.output_delay();
    let expected = (frames as f64 * f64::from(to) / f64::from(audio.sample_rate)).round() as usize;
    let mut out = Vec::new();
    let mut pos = 0;
    while out.len() < 2 * (delay + expected) {
        let take = (frames - pos).min(resampler.input_frames_next());
        let indexing = Indexing::new().input_offset(pos).partial_len(take);
        out.extend(resampler.process(&input, Some(&indexing)).unwrap().take_data());
        pos += take;
    }
    out[2 * delay..2 * (delay + expected)].to_vec()
}

#[test]
fn resample_is_identical_to_the_reference_implementation() {
    let cases = [
        (44_100, 48_000, 1, 100_000),
        (44_100, 48_000, 2, 100_001),
        (22_050, 48_000, 2, 5_000),
        (48_000, 44_100, 2, 70_001),
        (96_000, 48_000, 3, 30_000),
        (44_100, 48_000, 2, 700),
        (44_100, 48_000, 2, 1_024),
    ];
    for (from, to, channels, frames) in cases {
        let samples: Vec<f32> = (0..frames * channels)
            .map(|i| ((i * 7919) % 2003) as f32 / 1001.5 - 1.0)
            .collect();
        let audio = DecodedAudio::from_interleaved(from, channels as u16, samples).unwrap();
        let streamed = resample_to_stereo(&audio, to).unwrap();
        let reference = reference_resample(&audio, to);
        assert_eq!(streamed.len(), reference.len(), "{from}->{to} ch{channels} n{frames}");
        let worst = streamed
            .iter()
            .zip(&reference)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(worst < 1e-6, "{from}->{to} ch{channels} n{frames}: {worst}");
    }
}

#[test]
fn same_rate_preparation_is_a_plain_conversion() {
    let stereo = DecodedAudio::from_interleaved(48_000, 2, vec![0.1, 0.2, 0.3, 0.4]).unwrap();
    assert_eq!(to_stereo(&stereo), [0.1, 0.2, 0.3, 0.4]);
    let mono = DecodedAudio::from_interleaved(48_000, 1, vec![0.5, 0.6]).unwrap();
    assert_eq!(to_stereo(&mono), [0.5, 0.5, 0.6, 0.6]);
    let handle = PreparedAudio::new(&stereo, 48_000).unwrap();
    assert_eq!((handle.sample_rate(), handle.frames()), (48_000, 2));
    assert!((handle.duration_sec() - 2.0 / 48_000.0).abs() < 1e-12);
}

#[test]
fn resampling_keeps_length_and_pitch() {
    let mono = sine_frames(440.0, 44_100, 44_100, 1.0);
    let audio = DecodedAudio::from_interleaved(44_100, 1, mono).unwrap();
    let prepared = Prepared::from_decoded(&audio, 48_000).unwrap();
    assert_eq!(prepared.frames(), 48_000);
    let left: Vec<f32> = (0..48_000).map(|i| prepared.frame(i)[0]).collect();
    assert!((zero_crossing_freq(&left[2_000..46_000], 48_000) - 440.0).abs() < 0.2);
    let peak = left[2_000..46_000].iter().fold(0.0_f32, |m, v| m.max(v.abs()));
    assert!((peak - 1.0).abs() < 0.02, "{peak}");
}

#[test]
fn resampling_stays_aligned_with_the_source() {
    let mut mono = vec![0.0; 44_100];
    mono[22_050] = 1.0;
    let audio = DecodedAudio::from_interleaved(44_100, 1, mono).unwrap();
    let prepared = Prepared::from_decoded(&audio, 48_000).unwrap();
    let loudest = (0..prepared.frames() as i64)
        .max_by(|&a, &b| prepared.frame(a)[0].abs().total_cmp(&prepared.frame(b)[0].abs()))
        .unwrap();
    assert!((loudest - 24_000).abs() <= 1, "{loudest}");
}

#[test]
fn channel_layouts() {
    let mono = DecodedAudio::from_interleaved(48_000, 1, vec![0.25, 0.5]).unwrap();
    let p = Prepared::from_decoded(&mono, 48_000).unwrap();
    assert_eq!(p.frame(1), [0.5, 0.5]);
    let surround = DecodedAudio::from_interleaved(48_000, 3, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]).unwrap();
    let p = Prepared::from_decoded(&surround, 48_000).unwrap();
    assert_eq!((p.frame(0), p.frame(1)), ([1.0, 2.0], [4.0, 5.0]));
}

#[test]
fn fill_pads_with_silence_and_cubic_is_exact_on_samples() {
    let p = Prepared::from_channels(&[1.0, 2.0, 3.0], &[-1.0, -2.0, -3.0]);
    let mut out = [9.0; 10];
    p.fill(-1, &mut out);
    assert_eq!(out, [0.0, 0.0, 1.0, -1.0, 2.0, -2.0, 3.0, -3.0, 0.0, 0.0]);
    let mut out = [9.0; 4];
    p.fill(10, &mut out);
    assert_eq!(out, [0.0; 4]);
    assert_eq!(p.cubic(1.0), [2.0, -2.0]);

    let ramp = Prepared::from_channels(&[0.0, 1.0, 2.0, 3.0, 4.0], &[0.0, -1.0, -2.0, -3.0, -4.0]);
    let mid = ramp.cubic(2.25);
    assert!((mid[0] - 2.25).abs() < 1e-5 && (mid[1] + 2.25).abs() < 1e-5);
}
