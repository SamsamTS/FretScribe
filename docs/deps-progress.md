# Dependency update progress (prompt 22; spec: project doc claude/22-cargo-update.md)
Base `4696fd4` (main). Branch `deps/22-2026-11-30`. Linux needs libasound2-dev.

Status: [x] 0 · [ ] 1 · [ ] 2 · [ ] 3 · [ ] 4 · [ ] 5 · [ ] 6 · [ ] finish
**Next:** step 1.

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
