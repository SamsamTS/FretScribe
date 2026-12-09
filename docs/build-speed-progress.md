# Build speed progress (prompt 29)
Base commit: b9a7bb9 (main). Branch: perf/29-build-speed. Container: 2 cores.

## Status
- [x] 0 baseline
- [x] 1 profiles/linker (kept `fast-test`; lld change is a no-op, rustc already uses rust-lld)
- [x] 2 merge test binaries (24 -> 22 bins, 1086 passed/2 ignored; touch core 6.6s)
- [ ] 3 lighter deps
- [ ] 4 bloat (only if step 0 shows it)
- [ ] 5 docs
- [ ] finish (counts, dev/ proof, delete this file)

## Next
Step 3: lighter deps (egui not eframe outside app; dev/tests -> app dep; duplicates).

## Measurements

Env: 2 cores, rustc 1.97, ALSA dev installed (apt libasound2-dev) for the build. Profiles in force: only
`[profile.dev.package."*"] opt-level=3` and `...fretscribe-analysis opt-level=3`; no release/test overrides.
Everything below is `--release`, base b9a7bb9.

| Measurement | Baseline |
|---|---|
| cold `build --release --workspace` | 7m50s (user 14m37s) |
| warm no-op | 0.35s |
| touch core / notation / ui (`build --release`) | 59s / 60s / 32s |
| `test --release --workspace --no-run` (after build) | 138s |
| touch `dev/tests/unit/ui/grid.rs` (test --no-run) | 136s |
| test run only | ~3s (compile dominates; ~1086 tests, 24 binaries, 2 ignored) |
| `clippy --all-targets` cold / warm | 279s / 0.3s, 0 warnings |

Test counts (reference for later gates): 24 test binaries, 1086 passed, 0 failed, 2 ignored.
Biggest: 428, 272, 106, 103 tests in the four largest binaries; 3 integration files in dev/tests/tests/it (one target).
Timings (cold, top units): vello_cpu 57s, guitarpro 56s, egui 35s, x11rb-protocol 28s, syn 23s, zbus 22s,
accesskit_unix 22s, fretscribe-analysis 21s, fretscribe-ui 20s, zstd-sys 20s, fretscribe-audio 20s.
=> dependency tree (windowing/accesskit/zbus, vello_cpu, guitarpro) dominates cold; touching core/notation costs ~1 min
   because every dependent crate and test binary recompiles and links.
## Step 1 results (`cargo test --profile fast-test --workspace --no-run`)
| scenario | baseline | fast-test |
|---|---|---|
| cold | see baseline | 445s |
| touch core | 59s | 8.9s |
| touch unit test (ui) | 136s | 7.6s |
| touch ui | see baseline | 6.9s |
Tests: 24 binaries, 1086 passed, 0 failed, 2 ignored (unchanged).
