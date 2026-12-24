# Prompt 35 progress
Base `6e1f676` (main). Branch `deps/35-2026-12-24`.
Capture (temporary: hook in `export_gp5`, example `deps_capture`): `DEPS_CAPTURE=<dir> cargo test --release -p fretscribe-tests`, then `cargo run --release -p fretscribe-demos --example deps_capture -- <dir>`; baseline = same on the base versions.
Baseline: 1195 tests pass / 2 ignored, clippy clean, capture deterministic (6 LUT + 32 GP5 files). Windows check impossible (target download blocked).

- [x] 0 baseline
- [x] 1 cargo update (tests 1195/2, capture identical)
- [x] 2 egui 0.38.1 + resvg 0.50 (LUTs identical; Grid unstriped; name editor pinned to centre align; visual screenshot compare still to do)
- [x] 3 roxmltree 0.21.3 (ParsingOptions needs entity_resolver; no namespaced lookup collides)
- [ ] visual compare base vs new under Xvfb (worktree /tmp/basewt at 6e1f676)  <- **Next**
- [ ] finish
