# FretScribe conventions

FretScribe is a Windows desktop app in Rust (stable 1.95+, edition 2021) for transcribing guitar music from audio into sheet music and tablature.

| Crate | Content |
|---|---|
| `crates/core` | pure data model and logic, no UI or audio I/O (serde derives everywhere) |
| `crates/audio` | decoding and playback |
| `crates/analysis` | spectrogram, waveform peaks, onset, beat and harmony analysis |
| `crates/notation` | tab inference and staff layout (pure, no drawing) |
| `crates/export`, `crates/import` | MusicXML and Guitar Pro writers / readers |
| `crates/ui` | egui widgets |
| `crates/app` | the eframe binary |

- Units: seconds (f64) for audio-aligned things, beats (f64, quarter = 1.0) for musical ones, Hz (f32), MIDI numbers (u8, 69 = A4 = 440 Hz).
- DARK THEME ONLY: no theme switching, no `dark_mode` parameters. Colours, fonts, icons, widgets and layout: THEME_CONTRACT.md.
- Idiomatic Rust, no unwrap outside tests, unit tests for logic, clippy clean, `cargo fmt` before committing (`rustfmt.toml`).
- Comments are minimal, for senior readers: only what the code cannot say (invariant, subtle formula, workaround and why). No narration, no doc comments restating a signature, no commented-out code.

## App settings
`Session::prefs` / `prefs_mut` borrow one `RefCell`: never keep a borrow across the other, `if let` and `match` scrutinees included (runtime panic). Copy the value out, or hand a widget a copy and store it back.

## Saved files
By what a value belongs to: the project file (the music and what it needs to load; only this is in the undo history and marks a project unsaved), the per-project state file (`core::state::UiState`: how it is viewed and listened to) and `settings.json` (app-wide, `app::settings`).

Project file rules:
- A field at its default is not written (`core::wire`), so the default is part of the format: never take it from the settings; changing it changes existing files.
- `revision` goes up with a compatible addition (stays 0 until the first release); `version` only when an older app cannot safely read the file.
- Never `deny_unknown_fields`. Read optional fields with `wire::lenient` (or a sibling): an unreadable value is dropped alone, with what depends on it (`persist::drop_dependents`, `remove_dangling`). Unreadable required data and validation failures are errors; a newer `revision` alone never is.
- A newer `revision` or anything dropped makes the load `lossy`: history is discarded and the original is only overwritten after Save As.
- `persist::to_json` writes one array entry per line and keeps struct order (`preserve_order`); don't go back to `to_string_pretty`.
- `dev/tests/unit/core/format_shape.txt` lists every key and enum string; a test fails when the format changes.

## UI widgets
- Whole-physical-pixel sizes that hold controls scale with `pixels_per_point` (see `tracks::strip_pitch_px`).
- Music symbols in text are Bravura glyphs painted on their own (`FontFamily::Name(staff_view::FONT_NAME)`), never in an Inter string (Inter maps private-use code points to arrows and lacks U+2669).
- Colours, sizes, fonts come from `ui::theme` (`colour_guard` test; allow-list for notation and spectrogram palettes). Icons: SVGs in `crates/ui/assets/icons` via `kit::icon_at` / `kit::ibtn` (new icon: the file and a line in the `kit` list). Toolbar panels use `kit::tool_panel`.
- SVGs must render in resvg, which hides what Inkscape forgives: no clip path on a group (Inkscape's "Set Clip Group"; use plain "Set Clip") and no reference to a missing filter. `crates/app/build.rs` renders `logo/icon.svg` into the Windows `.exe` icon (needs `rc.exe` or `windres`).
- Popups, menus, dialogs, tooltips, toasts go through the kit (THEME_CONTRACT "Popups"), never `egui::Window`, `ComboBox`, `context_menu` or `on_hover_text`.
- A `layer_painter` paints over popups and modals: use `kit::overlay_painter`. Galleys coloured at paint time are laid out with `Color32::PLACEHOLDER`. `interact_size.y` is also every horizontal layout's first row height: leave it.
- Wheel input is consumed by `nav` at window level; a widget in the lanes that needs the plain wheel uses `kit::wheel` / `wheel_value`, not events or scroll deltas. Popups and messages already hold the plain wheel (`popups::keep_wheel`).
- Every drag must cancel with Esc or the other button. egui reports that as a normal drop: call `kit::drag_cancelled` before applying (restore what was applied live), use `kit::click_pos` and `kit::clicks_swallowed` for clicks, and clear temp drag state on a normal stop too.
- Never call another `egui::Context` method inside `data` / `data_mut` (deadlock, black window).
- Lane content scrolled out is only clipped: raw pointer reads must intersect with `ui.clip_rect()` (`LanePointer::visible`).
- eframe uses `glow` (`default-features = false`; its default is wgpu).
- egui blends translucent colours in gamma space, so `from_white_alpha` / `from_rgba_unmultiplied` come out dim: where paint must stand out use `from_rgba_premultiplied` with channels above the true value, picked on screen.
- Windows title bar: the last pixel row of the client area is off the window; Windows 10 shows only the top border (`title_bar/platform.rs` draws the rest); egui-winit updates the shadow only on `ViewportCommand::Decorations`, hence its resend with F11.
- A panel's separator covers its last point: content reaching the bottom edge needs a 1 pt margin.
- Controls of a collapsed toolbar group are not drawn: no state syncing in them that its button (`chip_input`) also needs.
- Bar lines are one line from header to tab bottom in `grid::bars_painter`'s layer (Middle). What goes under them (dimming, separators) is painted into that layer first, what goes with them after. Sheet and tab draw no measure lines. They take mouse input only in Edit measures, which locks notes, chords and keys.

## Tabs
- One `Screen` per tab (`App.tabs`); everything takes a tab id, never "the current screen". Polling, autosave and state files run for every tab; a hidden tab is paused and shows no dialog. Messages are per tab too (`App.toasts`).
- `Id::unique` ids are global, shared between tabs: use `kit::uid` (scoped by `kit::set_scope`) outside the title bar.
- Recovery copies are per tab (`autosave_path(dir, id, copy)`) with a `.origin` note of their source file; never store that path in the project.
- A second launch is decided in `main` before settings are touched (`instance`; the lock decides races). Open rules are pure (`tabs.rs`).

## Note editor drawing and pointer
- One painter (`spectro/paint.rs`, constants in `paint::style`) draws notes and links for the editor, previews, repeat copies and the `note_glyphs` demo; geometry is in `spectro/glyphs.rs`. The visual contract is the project docs `mockups/note_mockup_new.svg` (wins) and `mockups/note-editor-notes-links.svg` (generated by `mockups/gen_note_catalogue.py`).
- Bevels derive from `theme::accent()`. Stripes mark ghost, dead (half saturation, "X"), grace, stroke members and legato-slide targets, anchored at t = 0. Stripes and vibrato multiply what is under them (computed per face, egui cannot blend). A name shows only whole, clear of the bevel, its technique mark and link strokes (not their shadows). A legato arc has 45 degree base angles, flattened so no end passes vertical; sheet and tab curves are no higher than wide and vanish under `MIN_CURVE_W`; beams never tilt past 45 degrees. Repeat copies are opaque, darkened and desaturated, their ink faded; previews are translucent.
- Layers: note shadows, notes, link shadows, links, above grid and bar lines (while editing measures: below the dimming). Meshes are cached with the `NoteScene`; only text is laid out each frame.
- Text boxes following the cursor are one stack: add lines to `SpectrogramView::info`, don't paint your own at the pointer.
- Links are cosmetic, never hit. A right drag from a note released on empty space removes the link on the pointer's side (else draws). D removes brush strokes.
- Resize zones are min(h/2, w/2) inside each edge (a note no wider than its row has no body); notes under 6 px are picked around.
- While a gesture or mode is on (`State` not `Idle`), actions never touch the selection: they change what is being made (`gesture_key`: B, S, H, L pick the link kind, X the dead note) or do nothing. B on a bend being linked places its pre-bend.

## Note techniques
`Note::technique` holds one `Technique`, so techniques exclude each other; `vibrato` and `ghost` are bools. `unlink` clears the link source's slot unless it is `Dead`. To add a technique:
1. a `NoteAction` using `action::toggle_technique` (eligibility in `can_take`; link rules in `links::check_link`);
2. a keymap default and an `action_buttons` entry (`active` = pressed);
3. `technique` carried by `GlyphItem` / `GhostGlyph` / `StaffNote` for drawing; staff and tab waves and brackets go through `note_grid::paint_technique_marks`;
4. an SVG icon (generator: project doc `icons/gen_icons_techniques.py`);
5. the value in `format.rs` and `format_shape.txt` (after the first release: new `revision`).

Report notes needing re-tab in `Applied::affected`. Derived display data (let ring tails) is computed each frame, never stored.

## Playback sound
- `core::perform::performance` alone decides what is played. `PlayedNote` stays free of synth specifics (slap and pop are an `Articulation`). `auto_vibrato` is a listening aid: never stored, `false` for anything but playback.
- Karplus-Strong lives in `audio/src/synth.rs`, driven only through `NoteSynth`. The loop delay is cubic-interpolated because it moves during bends (an allpass clicks); changing the string filter means updating the compensation in `delay_length`. Tune presets by ear (`synth_presets` demo), at comparable loudness.

## Export and import
- Both formats come from one `Score` built from `staff::layout`: durations are the sheet's own. GP export is `.gp5` or `.gp` (GPIF zip, our `gpif.rs` with templates in `gpif/*.xml`; the `guitarpro` crate's `write_gp` output does not open).
- Never write a GPIF property or value from memory: read it from a Guitar Pro 7 file.
- The `guitarpro` crate omits the byte-length prefix on GP5 text fields; `gp5.rs` adds it, check any new field. GP5 has no double dots and one grace per note.
- Bends: GP graphs are per beat (each beat of a tied chain has its own, a hold is origin = destination); import reads first and last level, positions rounded to twelfths. Only `.gp` merges a bend with its landing note (MusicXML import cannot split one).
- A chain is stored on one fret (its lowest note's). Ties in a bend chain become chain steps on export and are written back on import. Links start at the END of a chain and on grace notes: both must be written and read. A dead note has no pitch in a file.
- `Score::build` is the only place import maps onto the model; `import::place` the only way into an existing project. Change shared tables (`notation`) once and keep the round-trip tests (`busy()` in `dev/tests/tests/it/import.rs`) green. Input is bounded (`MAX_BYTES`, `MAX_MEASURES`, XML and unzip caps) and the GP reader runs under `catch_unwind`.
- Validate GP5 with TuxGuitar's `GP5InputStream` (jars of the 1.6.x linux tarball, a small Java harness) and PyGuitarPro; MusicXML with `xmllint` on the 4.0 XSD.

## Repeats
The grid is linear; copies hold no notes and every edit runs on the source project. Views and playback read `Session::shown` (rebuilt in `refresh_model`), so copies need no drawing code: fold pointer times with `repeat::fold` (anchor kept while no gesture runs), map ids with `Session::source`, show `display_number`. Export lays out the expanded project and drops copy bars; import turns later occurrences into copies.

A section has two orders. The editor's (`members`) lets the marked measures open and close what the passes leave open; the written one (`compact`, `display_number`) ignores the marks, which passes edited one by one leave behind, so `||:` and `:||` in the app can sit off the written ends.

Repeat edits never move the audio outside the repeat: they `slide` measure contents between slots (times, tempos and signatures stay put), growing into empty measures and leaving one behind on removal. Only `Insert`/`Delete measure` change the grid.

## Decoding and dependencies
- Saved times are relative to the decoded audio: no decoder change may shift its start (`dev/tests/fixtures/align`; on upgrade compare old and new output on every format, truncated files included).
- Take APIs from the locked sources (`~/.cargo/registry/src`), not memory. `resvg` stays on `egui_extras`' version.
- Tests can't see changed widget defaults: on a UI upgrade compare old and new screenshots pixel by pixel under Xvfb.
- Windows reports no output underruns: a silent log does not rule out crackling.

## Colour maps
`LUT/*.svg` is the only definition of the palette colours (no copied stops, tests included). The shipped files are compiled into `analysis` (`BUILTIN_FILES`): editing them changes the built-ins.

## Harmony analysis
Tune by measurement: run the `harmony_eval` demo against ground truth before and after any constant change, on several recordings of different styles (the synthetic tests miss large losses and gains). Ground truth and audio stay outside the repo; nothing about the material (titles, charts, timings) goes into code, tests, docs or commits. A tempo range limits the bars fitted, not every `tempo_curve` reading.

## Tests and demos
Everything lives under `dev/`, which can be deleted without touching the product (delete it and drop `"dev/*"` from `members`). Product code never depends on it.
- `dev/demos` (`fretscribe-demos`): `cargo run --release -p fretscribe-demos --example <name>`.
- `dev/tests` (`fretscribe-tests`): integration tests, public API, one target in `tests/it/` (`mod` line in `main.rs`).
- `dev/tests/unit/<crate>/<module>.rs`: unit tests, attached as `#[cfg(all(test, dev_tests))] #[path = "../../../dev/tests/unit/<crate>/<module>.rs"] mod tests;`. The root `build.rs` sets `dev_tests` only if that folder exists.
- Every folder directly under `dev/` is a crate. Both declare dependencies as `[dev-dependencies]`.
- After moving `dev/` away and back, `touch dev/tests/unit` (stale `build.rs` result skips the tests). Never `git stash` to test its absence.

Builds:
- Gate: `cargo fmt --all`, `cargo clippy --profile fast-test --workspace --all-targets`, `cargo test --profile fast-test --workspace`. Use that profile for everything so one warm-up serves all.
- Fresh container (~7 min cold): `apt-get install -y libasound2-dev pkg-config`, then start `cargo test --profile fast-test --workspace --no-run` before planning. Run long jobs with `setsid nohup ... &` and poll: plain background jobs die on compaction or resume.
- Multi-step tasks: keep a short progress file in the repo, pushed with each commit, and delete it when done.
- A shallow clone may track only `main`: `git remote set-branches --add origin <branch> && git fetch origin <branch>`.
- Cloud sessions can't run the Windows check (`windows-gnu` std download is blocked).

Testing without hardware:
- Audio tests need no device (`Player::headless`, `NoteSynth::render_offline`; helpers in `dev/tests/unit/audio/testutil.rs`). For the real output path run the `play` demo with a throwaway `HOME` whose `.asoundrc` is `pcm.!default { type null }`.
- Headless widget tests: `theme::install_fonts` and `kit::install`, `tooltip_delay = f32::INFINITY`, a roomy `screen_rect`; send `ModifiersChanged` only when needed; images decode on another thread. `theme::medium()` panics without the fonts.
- App under Xvfb: a throwaway `HOME` (a killed app otherwise leaves a recovery dialog); no window manager (`xdotool windowfocus` before typing, file dialogs read as cancelled); `demo_project` writes a project to open; `WINIT_X11_SCALE_FACTOR` for scales 1, 1.25, 1.5, 2; send pointer moves and wheel notches separately.

`SnapGrid::new(&[])` is the default grid; "None" is `SnapGrid { divisions: Vec::new() }`.
