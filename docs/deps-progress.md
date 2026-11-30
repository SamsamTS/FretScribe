# Dependency update progress (prompt 22; spec: project doc claude/22-cargo-update.md)
Base `4696fd4` (main). Branch `deps/22-2026-11-30`. Linux needs libasound2-dev.

Status: [x] 0 · [x] 1 · [x] 2 · [x] 3 · [x] 4 · [ ] 5 · [ ] 6 · [ ] finish
**Next:** step 5.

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
