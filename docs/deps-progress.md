# Dependency update progress (prompt 22; spec: project doc claude/22-cargo-update.md)
Base `4696fd4` (main). Branch `deps/22-2026-11-30`. Linux needs libasound2-dev.

Status: [x] 0 · [x] 1 · [x] 2 · [x] 3 · [x] 4 · [x] 5 · [x] 6 · [ ] finish
**Next:** finish: full workspace run, docs, CONTRACT_CHANGES, remove temporary harness.

## Capture
`sh dev/tests/deps-capture/run.sh OUT [FIXTURES]`, then `dev/tests/deps-capture/compare.py BASE NEW [dec_|res_|lut_]`.
Lost container: capture again from the step 0 commit. 42 fixtures (ffmpeg 6.1.1); capture is deterministic; no real files.
Temporary: that folder, `dev/tests/unit/audio/deps_capture.rs` (+ its mod at the end of `resample.rs`), `dev/demos/examples/deps_capture_lut.rs`.

## Baseline
- `cargo test --release --workspace`: 945 passed, 0 failed. `cargo clippy --all-targets`: clean.
- Windows check: cannot run (static.rust-lang.org blocked, no windows-gnu std).
- `cargo tree -d`: base64 bitflags calloop calloop-wayland-source either fastrand foldhash getrandom hashbrown imagesize indexmap itertools kurbo libc linux-raw-sys log miniz_oxide nom phf phf_shared png regex(-automata,-syntax) resvg roxmltree rustix shlex siphasher smithay-client-toolkit svgtypes syn thiserror(-impl) usvg zvariant
- Decode oddities already in base: WAV INFO tags end in `\0`; AIFF ID3 and MP3 ID3v1-only tags are not read; truncated faststart M4A fails (UnexpectedEof); other truncated files load.

## Findings for the report
- Step 1: 40 lockfile updates; no audio, egui/eframe/winit or windows* changes. Notable: env_logger 0.11.12, uuid 1.29.3, jiff 0.2 to 1.0.3 (via env_logger), webbrowser 1.2.8. Capture identical to base; 945 tests, clippy clean; same duplicate set.
- Step 2: resvg 0.45. All six built-in LUTs byte-identical. cargo tree -d: resvg, usvg, svgtypes, roxmltree, imagesize, siphasher, base64 duplicates gone.
- Step 3: rfd 0.18, no code change. Linux only: portal now goes through libdbus-1 loaded at run time (zenity fallback), no new build dependency; README updated (tell the user). Windows backend: windows-sys 0.59 to 0.61.
- Step 4: rubato 5.1.0. process_all_into_buffer replaces Sink/load/flush (needs >=5.0.1); a small StereoView adapter reads the decoded audio in place (unsafe trait, safe indexing only), so still one large allocation. Output truncated from rubato's ceil to round. Gate: 72 cases, same lengths, lag 0, largest diff 6.0e-7.
- Step 5: rodio 0.23 / cpal 0.18.2. BufferSize::Default kept (from_device would force 50 ms; both cpal versions ask WASAPI for duration 0 = minimum shared buffer; open_sink_or_fallback fallback configs also use Default). cpal 0.18 only raises WASAPI thread priority with feature 'realtime' (0.15 always did): cpal added as a cfg(windows) direct dep of audio for the feature (MMCSS, fallback TIME_CRITICAL; adds audio_thread_priority). Stream errors go to log::error, occurrences 1,2,4,8... (xrun and others counted apart). Default output is now WASAPI's virtual default device; on device switch/unplug 0.18.2 reports StreamInvalidated/DeviceNotAvailable, rerouting behaviour unverified. Linux smoke test: play demo on ALSA null device opens and plays. Unverified: all of Windows (not even compiled), fallback path, latency, thread priority, device change, 44.1/48 kHz.
- Step 6: symphonia 0.6.1 (default features now add opt-simd and ape/id3v1/id3v2 metadata). Gate vs 0.5, 42 fixtures: zero lag everywhere; MP3/FLAC/WAV/AIFF samples identical; AAC and Vorbis max diff 1.8e-7. Exceptions: intact AIFF loses 1 frame (0.5 decoded the next chunk id as audio); very short Ogg (tiny fixture) now trims end padding 4800->4410, start unchanged; truncated faststart M4A still fails, other message. Truncation sweep (204 cuts) matches 0.5 except that AIFF frame. Fixes: AIFF probe retried unseekable (truncated AIFF); upstream bug, riff 0.6.1 drops WAV INFO, so metadata.rs reads it; ID3v1/APE ranked after others. Tags: AIFF now read, ID3v1-only now read, WAV lost trailing NUL. Tests: dev/tests/fixtures/align + unit/audio/{decode,metadata}.rs. 171 tests on audio/app/tests, clippy clean.
