# Cleanup progress (prompt 99)

Base: `main` @ 0a4c670 · Branch: `cleanup/99-2026-12-13` · Phase: 2 files
Build/test with `--profile fast-test` (docs/CONVENTIONS.md).

**Next:** `analysis`.

## Baseline
`cargo test` all pass, `cargo clippy --all-targets` 0 warnings.

## Cross-file notes
- app memory: `DecodedAudio` holds mono + interleaved and `PreparedAudio` another stereo copy: check what app keeps alive.
- `core::tracks::project_end_sec` is used only by tests: check `app` for a duplicate, else remove.
- `valid_links`/`grace_target`/`link_of` clone or rebuild NoteTimes per call: check ui callers for per-frame use.
- `outgoing`/`incoming`/`note` are linear: watch for loops over all notes in ui/notation/export.
- Unused by product, only tests: `measures::set_time_sig`, `UndoStack::{with_limit,undo_weight,redo_weight}` (left).

## Deferred
- audio callback frees memory: `engine::apply` drops replaced `TrackState`s (Stretchers, maybe the last `Arc<Prepared>`: a whole track) on `SetTracks`, and the old performance (one Arc per note) on `SetPerformance`. Approach: send the old values back over a channel drained by `Player` (or a small drop thread). Gain: no large dealloc in the callback. Risk: low; needs a headless test.

## Done
- perf(audio): the performance is filtered, sorted and allocated on the caller's thread, not in the audio callback (not measured).
- perf: `ring_ends` quadratic to n log n: 307 ms -> 2.3 ms per call (4000 notes, all measures let ring), called per frame by the lanes.
- core: removed test-only APIs (remove_notes, set_let_ring_range, set_grace_kind, remove_grace, unlink_legato, chain_fits_one_string); shared `note_mut` and `check_index`; small simplifications.

## core
All files done.

## audio
All files done.

## analysis
| file | lines | state |
|---|---|---|
| beatfit/fit.rs | 165 | todo |
| beatfit/mod.rs | 266 | todo |
| beatfit/synth.rs | 104 | todo |
| cqt.rs | 231 | todo |
| display.rs | 72 | todo |
| dsp.rs | 8 | todo |
| error.rs | 9 | todo |
| harmony/barline.rs | 192 | todo |
| harmony/bars.rs | 168 | todo |
| harmony/beats.rs | 242 | todo |
| harmony/mod.rs | 277 | todo |
| harmony/tonal.rs | 436 | todo |
| lib.rs | 31 | todo |
| lut.rs | 116 | todo |
| notes.rs | 52 | todo |
| pitchref.rs | 264 | todo |
| render.rs | 155 | todo |
| spectrogram.rs | 211 | todo |
| sync.rs | 473 | todo |
| waveform.rs | 291 | todo |

## notation
| file | lines | state |
|---|---|---|
| lib.rs | 4 | todo |
| staff/mod.rs | 440 | todo |
| staff/quant.rs | 129 | todo |
| staff/spell.rs | 71 | todo |
| staff/value.rs | 176 | todo |
| tab/label.rs | 63 | todo |
| tab/mod.rs | 117 | todo |
| tab/solve.rs | 623 | todo |

## export
| file | lines | state |
|---|---|---|
| gp5.rs | 133 | todo |
| lib.rs | 45 | todo |
| musicxml.rs | 297 | todo |
| options.rs | 54 | todo |
| score.rs | 462 | todo |

## import
| file | lines | state |
|---|---|---|
| gp.rs | 163 | todo |
| lib.rs | 134 | todo |
| musicxml.rs | 305 | todo |
| place.rs | 60 | todo |
| score.rs | 513 | todo |

## ui
| file | lines | state |
|---|---|---|
| grid/drag.rs | 46 | todo |
| grid/draw.rs | 64 | todo |
| grid/event.rs | 59 | todo |
| grid/header.rs | 438 | todo |
| grid/lines.rs | 103 | todo |
| grid/mod.rs | 364 | todo |
| grid/style.rs | 25 | todo |
| kit.rs | 632 | todo |
| lib.rs | 28 | todo |
| nav/input.rs | 197 | todo |
| nav/maths.rs | 262 | todo |
| nav/mod.rs | 241 | todo |
| nav/tuning.rs | 51 | todo |
| note_editor/action.rs | 485 | todo |
| note_editor/buttons.rs | 126 | todo |
| note_editor/clip.rs | 148 | todo |
| note_editor/draw.rs | 405 | todo |
| note_editor/editor.rs | 816 | todo |
| note_editor/exact.rs | 92 | todo |
| note_editor/grace_entry.rs | 172 | todo |
| note_editor/input.rs | 123 | todo |
| note_editor/keymap.rs | 239 | todo |
| note_editor/mod.rs | 56 | todo |
| note_editor/modify.rs | 227 | todo |
| note_editor/overlay.rs | 51 | todo |
| note_editor/select.rs | 116 | todo |
| note_grid.rs | 176 | todo |
| overview/logic.rs | 244 | todo |
| overview/mod.rs | 465 | todo |
| overview/ruler.rs | 53 | todo |
| overview/waveform.rs | 156 | todo |
| popups.rs | 789 | todo |
| spectro/glyphs.rs | 491 | todo |
| spectro/mod.rs | 365 | todo |
| spectro/notes.rs | 245 | todo |
| spectro/pointer.rs | 87 | todo |
| spectro/readout.rs | 46 | todo |
| spectro/seek_line.rs | 11 | todo |
| spectro/waveform.rs | 63 | todo |
| staff_view/links.rs | 79 | todo |
| staff_view/mod.rs | 576 | todo |
| tab_view/colors.rs | 19 | todo |
| tab_view/draw.rs | 317 | todo |
| tab_view/edit.rs | 241 | todo |
| tab_view/menu.rs | 75 | todo |
| tab_view/mod.rs | 426 | todo |
| tabs.rs | 126 | todo |
| theme.rs | 249 | todo |
| title_bar/mod.rs | 270 | todo |
| title_bar/platform.rs | 62 | todo |
| title_bar/resize.rs | 31 | todo |
| title_bar/strip.rs | 203 | todo |
| toolbar_layout.rs | 307 | todo |
| tracks/events.rs | 31 | todo |
| tracks/geometry.rs | 71 | todo |
| tracks/header.rs | 376 | todo |
| tracks/lane.rs | 325 | todo |
| tracks/lanes.rs | 217 | todo |
| tracks/mod.rs | 21 | todo |
| tracks/offset.rs | 73 | todo |
| tracks/region.rs | 122 | todo |
| view.rs | 213 | todo |

## app
| file | lines | state |
|---|---|---|
| app.rs | 1168 | todo |
| autosave.rs | 90 | todo |
| editor.rs | 569 | todo |
| export_form.rs | 120 | todo |
| fits.rs | 62 | todo |
| form.rs | 312 | todo |
| form_ui.rs | 547 | todo |
| home.rs | 255 | todo |
| import_form.rs | 167 | todo |
| instance.rs | 95 | todo |
| instance_unix.rs | 46 | todo |
| instance_windows.rs | 81 | todo |
| jobs.rs | 217 | todo |
| lib.rs | 37 | todo |
| loader.rs | 246 | todo |
| luts.rs | 59 | todo |
| main.rs | 37 | todo |
| paths.rs | 70 | todo |
| player_sync.rs | 106 | todo |
| session.rs | 915 | todo |
| settings.rs | 205 | todo |
| store.rs | 123 | todo |
| tabs.rs | 44 | todo |
| toolbar.rs | 609 | todo |
| toolbar/frame.rs | 291 | todo |
| writer.rs | 187 | todo |

## manifests, build scripts, docs
- todo: Cargo.toml (root + crates), build.rs ×n, README.md, docs/
