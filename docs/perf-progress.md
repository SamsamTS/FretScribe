# Perf progress (prompt 102, branch perf/ui-hover-playback)

Measure: `cargo run --profile fast-test -p fretscribe-demos --example perf_baseline` (throwaway harness, not committed; headless egui `Context::run` + tessellate, 2560x1440 at 1x, synthetic 120 s project with 480 notes). Linux numbers only.

## Done
- Branch created off main; harness written.

## Next (after step 1: waveform mesh cached, 3.50→2.39 static)
- Step 1: baseline numbers, rank suspects.

## Numbers (ms/frame, mean)
| step | static | sweep | playing |
|------|--------|-------|---------|

## Baseline (fast-test profile, mean ms/frame)
static 3.50 / sweep 3.39 / playing 3.19 (the static frame costs the same: a frame is ~3.4 ms whatever the input, so cost = frames/s x base frame).
Callgrind share of one frame (editor::show 56%, tessellate 42%; of show): overview waveform `build_mesh` 38% (not in the prompt's list), lane `WaveformView::paint` 22%, `GridOverlay` dotted lines 19%, `SpectrogramView::show` 13% (NoteScene::build 8%), tab notes 7%.

## Step A (extra, biggest hit): waveform meshes cached (`overview::waveform::cached_mesh`, overview + lane waveform)
static 2.39 / sweep 2.42 / playing 2.33 ms.
Remaining suspects by callgrind: grid dotted lines, lane waveform peaks fetch, NoteScene build/hit_test, tab notes, text layouts; then repaint audit.

## Step B: grid lines cached (`kit::memo_shape`, also used by the waveform meshes)
static 2.19 / sweep 2.24 / playing 2.18 ms. Gate green (1162 tests).
Next: lane peaks fetch, NoteScene cache + hit_test (step 2), ghost clone (3), texture margin (4), text layouts (5), repaint audit (6).

## Step 2: NoteScene cached in `SpectroCache` (geometry + notes + times unchanged). `hit_test` fn has no product caller (test API only), left alone.
static 2.11 / sweep 2.16 / playing 2.09 ms. Test: `the_note_scene_is_built_once_while_only_the_pointer_moves`. Gate green. `NoteTimes` gains `PartialEq` (additive, core).

## Step 4: spectrogram texture 3x the visible window (`TEXTURE_SPAN`), re-render only when the view leaves it
static 2.08 / sweep 2.11 / playing 2.04 ms; playing max 5.66 -> 2.23 (render spikes gone). Test: `scrolling_inside_the_texture_margin_does_not_render`. Gate green.
Visual note: sub-pixel scroll now shifts the UVs of an existing texture (bilinear) instead of re-rendering at the exact offset: tiny softening possible, check on Windows.
Step 3 (ghost clone): only on gestures, not on hover; not in the measured scenarios. Still to look: clone sites during drags.
Next: step 6 repaint audit, step 5 text layouts, step 3, final measure + CONTRACT_CHANGES entry.

## Step 6: repaint audit
Every `request_repaint*` site is conditional (animation/drag/menu/timer/busy); settled spectro view with a static pointer reports no repaint (test `a_settled_view_with_a_static_pointer_requests_no_repaint`; full editor harness too: repaint_delay = MAX after settling). Left: tab menu open repaints every frame (`tab_view/mod.rs` ~527), playing/busy polls at 16 ms (`app.rs`), both by design.
## Step 5: skipped (text layout under 0.2 ms/frame in the profile). Step 3: ghost clone only runs in gestures, not hover, not measured.
## Final (fast-test, headless, ms/frame): static 3.50->2.08, sweep 3.39->2.11, playing 3.19->2.04 (max 5.66->2.23 before/after the texture margin).

Note: main is not rustfmt-formatted and has no rustfmt.toml; never run `cargo fmt` on it (it rewrites ~270 files).
