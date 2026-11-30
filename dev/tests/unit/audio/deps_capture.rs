//! Temporary (prompt 22): dumps decode, tag and resample results to compare across versions.
//! DEPS_FIXTURES=dir DEPS_CAPTURE=dir cargo test --release -p fretscribe-audio deps_capture
use super::*;
use std::fs;
use std::path::PathBuf;

fn write(out: &std::path::Path, name: &str, info: String, samples: &[f32]) {
    let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    fs::write(out.join(format!("{name}.f32")), bytes).unwrap();
    fs::write(out.join(format!("{name}.txt")), info).unwrap();
}

#[test]
fn capture() {
    let (Some(fixtures), Some(out)) = (std::env::var_os("DEPS_FIXTURES"), std::env::var_os("DEPS_CAPTURE"))
    else {
        return;
    };
    let out = PathBuf::from(out);
    fs::create_dir_all(&out).unwrap();

    for entry in fs::read_dir(fixtures).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let tags = crate::read_tags(&path);
        let (info, samples) = match crate::decode_file(&path) {
            Ok(a) => (
                format!("ok rate={} channels={} frames={}", a.sample_rate, a.channels, a.frames()),
                a.interleaved,
            ),
            Err(e) => (format!("error {e:?}"), Vec::new()),
        };
        write(&out, &format!("dec_{name}"), format!("{info}\n{tags:?}\n"), &samples);
    }

    for (from, to) in [(44_100, 48_000), (48_000, 44_100), (22_050, 48_000), (96_000, 48_000)] {
        for channels in [1usize, 2, 3] {
            for frames in [700usize, 1_024, 100_001] {
                for kind in ["sweep", "impulse"] {
                    let samples: Vec<f32> = (0..frames * channels)
                        .map(|i| {
                            let (n, c) = (i / channels, i % channels);
                            let v = if kind == "sweep" {
                                let t = n as f64 / f64::from(from);
                                (std::f64::consts::TAU * (100.0 + 2_000.0 * t) * t).sin() as f32 * 0.7
                            } else if n % 313 == 5 {
                                0.9
                            } else {
                                0.0
                            };
                            v * (1.0 - 0.3 * c as f32)
                        })
                        .collect();
                    let audio = DecodedAudio::from_interleaved(from, channels as u16, samples).unwrap();
                    let prepared = Prepared::from_decoded(&audio, to).unwrap();
                    write(
                        &out,
                        &format!("res_{from}_{to}_ch{channels}_n{frames}_{kind}"),
                        format!("ok rate={to} channels=2 frames={}\n", prepared.frames()),
                        &prepared.samples,
                    );
                }
            }
        }
    }
}
