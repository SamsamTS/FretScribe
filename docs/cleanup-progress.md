# Cleanup progress (prompt 99)

Base: `main` @ 0a4c670 · Branch: `cleanup/99-2026-12-13` · Phase: 2 files
Build/test with `--profile fast-test` (docs/CONVENTIONS.md).

**Next:** manifests, build scripts, docs

## Baseline
`cargo test` all pass, `cargo clippy --all-targets` 0 warnings.

## Cross-file notes
- note_editor::action `eligible`/`can_take` and `apply_changes`' unknown-id check are still quadratic in the selection (per command, not per frame).
- (done) app memory: `DecodedAudio` holds mono + interleaved and `PreparedAudio` another stereo copy: check what app keeps alive.
- `core::tracks::project_end_sec` is used only by tests: check `app` for a duplicate, else remove.
- `valid_links`/`grace_target`/`link_of` clone or rebuild NoteTimes per call: check ui callers for per-frame use.
- `outgoing`/`incoming`/`note` are linear: watch for loops over all notes in ui/notation/export.
- Unused by product, only tests: `measures::set_time_sig`, `UndoStack::{with_limit,undo_weight,redo_weight}` (left).

## Deferred
- `analysis::beatfit::synth` (104 lines of test signals) is compiled into the product but only used by `dev/` (tests, `beatfit_bench`, app unit test). Approach: move under `dev/` or behind a `test-support` feature like `core::testkit`. Gain: less product code. Risk: none.
- audio callback frees memory: `engine::apply` drops replaced `TrackState`s (Stretchers, maybe the last `Arc<Prepared>`: a whole track) on `SetTracks`, and the old performance (one Arc per note) on `SetPerformance`. Approach: send the old values back over a channel drained by `Player` (or a small drop thread). Gain: no large dealloc in the callback. Risk: low; needs a headless test.

- bug (minor): `import::score::merge_ties` (tied note without a string) and `export::score::build` (tie leading into a bend) pick from a `HashMap` in random order when several notes of one pitch qualify. Approach: pick the lowest key / latest id. Gain: deterministic files. Risk: low.
- `ui::tab_view::edit` (`menu_model` with a multi-selection, `apply` SetString/MoveString/Cycle/Reset) calls `notation::tab::group_options` once per selected id, and each call rebuilds the link graph over all notes: quadratic, seconds-long on a whole large song. Approach: a batch entry point in `notation::tab::solve` that runs `read_links` once. Gain: right-click / string moves on large selections. Risk: low-medium (placement must see notes already moved); tests exist in tab_view.
- bug: undoing "Remove track" (or redoing "Add track") restores the track without its audio: `app::editor` `RemoveRequested` and `Session::store_prune` drop the decoded data, and `Session::undo_redo` never reloads it (only reopening the project does). Approach: after undo/redo, `load_tracks` for tracks with audio that are neither in `store` nor loading (or keep removed data while the undo stack can restore it). Gain: undo works for tracks. Risk: low; needs an app session test.
- `app::app::tile_status`: home screen fully loads and parses every recent project on the UI thread on each status refresh (every few seconds). Approach: cache per path keyed by file mtime (audio existence still checked), or refresh on a worker. Gain: no periodic stall with big recents; not measured. Risk: low.

## Done
- perf: note editor with a large selection (4000 notes, all selected): header buttons 1172 ms -> 0.19 ms per frame, drag preview 102 ms -> 6.8 ms per frame (indexed lookups in buttons, modify, core overlap).
- export, import: small simplifications.
- notation: removed unused label styles; compound-meter grouping now one `TimeSignature::beat_group` (core, notation, analysis); small tidy-ups.
- analysis: shared moving mean; beat snapping finds the onset floor once instead of per beat (not measured).
- perf(audio): the performance is filtered, sorted and allocated on the caller's thread, not in the audio callback (not measured).
- perf: `ring_ends` quadratic to n log n: 307 ms -> 2.3 ms per call (4000 notes, all measures let ring), called per frame by the lanes.
- core: removed test-only APIs (remove_notes, set_let_ring_range, set_grace_kind, remove_grace, unlink_legato, chain_fits_one_string); shared `note_mut` and `check_index`; small simplifications.
- ui: shared medium13 font and icon painter; removed unused icons, nav API, TimelineView zoom_around/clamp.
- perf(ui): spectrogram note drawing no longer quadratic in visible notes (not measured).
- perf(ui): tab brush strokes drawn without per-note scans of the whole project (not measured).
- perf(ui): ring tails computed once for all lanes; caches of removed lanes dropped; unused LaneOutput.spectro_rect removed.
- perf(app): no second copy of each track's mono signal held while loading; one tempo map less per editor frame.
- perf(app): sync alignment no longer copies a signal already at the target rate; removed the ignored `EstimateUpdate::Duration`.
- app: form_ui passthrough helpers inlined; no-op galley format removed in home; demo zoom now local (`TimelineView::zoom_around` removal had broken harmony_demo)
- fix: playback silent in the app (frame count was read from the mono signal the loader had moved out); regression assert in loader test
- core: unused `project_end_sec` removed

## core
All files done.

## audio
All files done.

## analysis
All files done.

## notation
All files done.

## export
All files done.

## import
All files done.

## ui
All files done.
| file | lines | state |
|---|---|---|
| grid/drag.rs | 46 | done |
| grid/draw.rs | 64 | done |
| grid/event.rs | 59 | done |
| grid/header.rs | 438 | done |
| grid/lines.rs | 103 | done |
| grid/mod.rs | 364 | done |
| grid/style.rs | 25 | done |
| kit.rs | 632 | done |
| lib.rs | 28 | done |
| nav/input.rs | 197 | done |
| nav/maths.rs | 262 | done |
| nav/mod.rs | 241 | done |
| nav/tuning.rs | 51 | done |
| note_editor/action.rs | 485 | done |
| note_editor/buttons.rs | 126 | done |
| note_editor/clip.rs | 148 | done |
| note_editor/draw.rs | 405 | done |
| note_editor/editor.rs | 816 | done |
| note_editor/exact.rs | 92 | done |
| note_editor/grace_entry.rs | 172 | done |
| note_editor/input.rs | 123 | done |
| note_editor/keymap.rs | 239 | done |
| note_editor/mod.rs | 56 | done |
| note_editor/modify.rs | 227 | done |
| note_editor/overlay.rs | 51 | done |
| note_editor/select.rs | 116 | done |
| note_grid.rs | 176 | done |
| overview/logic.rs | 244 | done |
| overview/mod.rs | 465 | done |
| overview/ruler.rs | 53 | done |
| overview/waveform.rs | 156 | done |
| popups.rs | 789 | done |
| spectro/glyphs.rs | 491 | done |
| spectro/mod.rs | 365 | done |
| spectro/notes.rs | 245 | done |
| spectro/pointer.rs | 87 | done |
| spectro/readout.rs | 46 | done |
| spectro/seek_line.rs | 11 | done |
| spectro/waveform.rs | 63 | done |
| staff_view/links.rs | 79 | done |
| staff_view/mod.rs | 576 | done |
| tab_view/colors.rs | 19 | done |
| tab_view/draw.rs | 317 | done |
| tab_view/edit.rs | 241 | done |
| tab_view/menu.rs | 75 | done |
| tab_view/mod.rs | 426 | done |
| tabs.rs | 126 | done |
| theme.rs | 249 | done |
| title_bar/mod.rs | 270 | done |
| title_bar/platform.rs | 62 | done |
| title_bar/resize.rs | 31 | done |
| title_bar/strip.rs | 203 | done |
| toolbar_layout.rs | 307 | done |
| tracks/events.rs | 31 | done |
| tracks/geometry.rs | 71 | done |
| tracks/header.rs | 376 | done |
| tracks/lane.rs | 325 | done |
| tracks/lanes.rs | 217 | done |
| tracks/mod.rs | 21 | done |
| tracks/offset.rs | 73 | done |
| tracks/region.rs | 122 | done |
| view.rs | 213 | done |

## app
| file | lines | state |
|---|---|---|
| app.rs | 1168 | done |
| autosave.rs | 90 | done |
| editor.rs | 569 | done |
| export_form.rs | 120 | done |
| fits.rs | 62 | done |
| form.rs | 312 | done |
| form_ui.rs | 547 | done |
| home.rs | 255 | done |
| import_form.rs | 167 | done |
| instance.rs | 95 | done |
| instance_unix.rs | 46 | done |
| instance_windows.rs | 81 | done |
| jobs.rs | 217 | done |
| lib.rs | 37 | done |
| loader.rs | 246 | done |
| luts.rs | 59 | done |
| main.rs | 37 | done |
| paths.rs | 70 | done |
| player_sync.rs | 106 | done |
| session.rs | 915 | done |
| settings.rs | 205 | done |
| store.rs | 123 | done |
| tabs.rs | 44 | done |
| toolbar.rs | 609 | done |
| toolbar/frame.rs | 291 | done |
| writer.rs | 187 | done |

## manifests, build scripts, docs
- todo: Cargo.toml (root + crates), build.rs ×n, README.md, docs/
