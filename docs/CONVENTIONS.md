# FretScribe conventions

```text
Project: "fretscribe" (display name "FretScribe"), a Windows desktop app in Rust (stable toolchain 1.95+, edition 2021) for transcribing guitar music from audio into sheet music + tablature.
Cargo workspace layout:
  crates/core      - pure data model + logic, no UI, no audio I/O (serde derives everywhere)
  crates/audio     - decoding + playback
  crates/analysis  - spectrogram, waveform peaks, onset/beat analysis
  crates/notation  - tab inference + staff layout (pure logic, no drawing)
  crates/export    - MusicXML and Guitar Pro writers
  crates/import    - MusicXML and Guitar Pro readers
  crates/ui        - egui widgets (spectrogram view, grid overlay, note editor, staff/tab view)
  crates/app       - the eframe binary that wires everything together

Time is stored in SECONDS (f64) for audio-aligned things, and in BEATS (f64, quarter note = 1.0) for musical things. Frequencies in Hz (f32). MIDI note numbers are u8 (60 = middle C, 69 = A4 = 440 Hz).

Theme: the application is DARK THEME ONLY. There is no light theme and no theme switching; use `egui::Visuals::dark()` once at startup and design every color (grid lines, notes, staff, tab, menus, string colors) for dark backgrounds, with no `dark_mode` parameters anywhere.
Code quality: idiomatic Rust, no unwrap in non-test code, unit tests for logic, `cargo clippy` clean. COMMENTS: keep them minimal. The readers are senior developers, so write self-explanatory code and comment only what the code cannot say (a non-obvious invariant, a subtle formula, a workaround and its reason). No narration of what the next line does, no doc comments that merely restate a name or signature, no commented-out code; a short module-level comment is enough for a non-trivial algorithm.
```

Theme: see THEME_CONTRACT.md for colours, fonts, icons, shared widgets and layout rules.

## App settings
`Session::prefs` / `prefs_mut` borrow one `RefCell`: never keep a borrow across the other, `if let` and `match` scrutinees included (it panics at run time). Copy the value out, or hand a widget a copy and store it back.

## Saved files
Three places, by what a value belongs to: the project file (the music and what it needs to load; only these are in the undo history and mark a project unsaved), the per-project state file (how this project was being looked at and listened to: `core::state::UiState`) and `settings.json` (app-wide preferences, `app::settings`).

Project file rules:
- A field at its default is not written (`core::wire`), so the default is part of the format: never take it from the settings, and changing it changes existing files.
- `revision` goes up with a compatible addition (it stays 0 until the first release); `version` only when an older app cannot safely read the file, which it then rejects.
- Never `deny_unknown_fields`. An optional field is read with `wire::lenient` (or a sibling): an unreadable value is dropped alone. What depends on it is dropped too (`persist::drop_dependents`, `remove_dangling`). Unreadable required data and validation failures are errors; a newer `revision` alone never is.
- A newer `revision` or anything dropped makes the load `lossy`: the history is discarded and the app only overwrites the original after a Save As.
- `persist::to_json` writes arrays of objects one entry per line (half the size, still diffable) and keeps struct order (`serde_json`'s `preserve_order`: without it `Value` sorts keys). Don't go back to `to_string_pretty`.
- `dev/tests/unit/core/format_shape.txt` lists every key and enum string; the test and its compile-time guards fail when the format changes.

## UI widgets
- Whole-physical-pixel sizes that hold controls must scale with `pixels_per_point` (see `tracks::strip_pitch_px`).
- Music symbols in text (the tempo's note) are Bravura glyphs painted on their own with `FontFamily::Name(staff_view::FONT_NAME)`: Inter maps some private-use code points to arrows and the standard notes (U+2669) are missing from every font in use, so never put them in an Inter string.
- Colours, sizes and fonts come from `ui::theme`; icons are the SVGs of `crates/ui/assets/icons` drawn with `kit::icon_at`/`kit::ibtn` (a new icon is one file plus one line in the `kit` icon list). Toolbar-like panels use `kit::tool_panel`; popups use `kit::popup`.
- Wheel input is read once at window level by `nav` and consumed before widgets. A widget inside the lanes that needs the plain wheel must read it with `kit::wheel`/`wheel_value` (they claim it for the frame); reading `Event::MouseWheel` or the scroll deltas directly will not work there.
- Every drag must be cancellable with Esc or the other button. egui reports such an end as a normal drop, so while dragging call `kit::drag_cancelled` before applying anything (restore what was applied live); read left clicks with `kit::click_pos` and guard other clicks with `kit::clicks_swallowed`. Drag state kept in egui temp memory must also be removed on a normal stop, or a later Esc acts on the stale entry.
- eframe uses the `glow` renderer (`default-features = false`; its default is wgpu).
- egui blends translucent colours in gamma space, so `from_white_alpha` / `from_rgba_unmultiplied` come out dim. Where a paint must stand out, write `from_rgba_premultiplied` with colour channels above the true premultiplied value, picked on screen.
- Every popup, menu, dialog, tooltip and toast goes through the kit (THEME_CONTRACT "Popups"), never `egui::Window`, `ComboBox`, `context_menu` or `on_hover_text`; no colour outside `theme` (`colour_guard` test, allow-list for notation and spectrogram palettes).
- egui draws a layer that is not a registered area after every area of its order, so a `layer_painter` paints over popups and modals: use `kit::overlay_painter`. Galleys whose colour is chosen at paint time must be laid out with `Color32::PLACEHOLDER`. `interact_size.y` is also the first row height of every horizontal layout, so it stays egui's.
- Title bar on Windows (winit's undecorated shadow): the last pixel row of the client area is off the window; Windows 10 shows only the top border (`title_bar/platform.rs` draws the rest); egui-winit updates the shadow only on `ViewportCommand::Decorations`, hence its resend with F11.
- A panel's separator line covers its last point: content that reaches the bottom edge needs a 1 pt bottom margin, or its border disappears (the overview).
- Never call another `egui::Context` method (`request_repaint`, `has_focus`...) inside `data`/`data_mut`: both lock the context and the app deadlocks (a black window).
- Controls of a collapsible toolbar group are not drawn while it is collapsed: don't put state syncing in them that its button (`chip_input`) also needs.
- Content scrolled out of the lanes is only clipped: its rects still reach under the header and the sheet. Raw pointer reads must intersect them with `ui.clip_rect()` (`LanePointer::visible`).

## Tabs
- One `Screen` per tab (`App.tabs`); everything takes a tab id, never "the current screen". Polling, autosave and state files run for every tab; a tab out of sight is paused and shows no dialog of its own.
- egui ids made with `Id::unique` are global, so two tabs showing the same track would share widget state: use `kit::uid` (scoped per tab by `kit::set_scope`) outside the title bar.
- Recovery copies are per tab (`autosave_path(dir, id, copy)`), with a `.origin` note of the file they came from; never store that path in the project.
- A second launch is decided in `main` before settings are touched (`instance`); the lock decides races. Rules for where an open lands are pure (`tabs.rs`).

## Note techniques
A technique is one `Technique` value in the single `Note::technique` slot (so techniques exclude each other). Beware: `unlink` clears that slot on the link source. To add one: a `NoteAction` using `action::toggle_technique` (eligibility in `can_take`; dead and harmonic notes take no link, enforced for every link path in `links::check_link`; vibrato is not a `Technique` but `Note::vibrato`, allowed on every note but dead ones), a keymap default, an `action_buttons` entry (`active` = pressed), `technique` carried by `GlyphItem`/`GhostGlyph`/`StaffNote` for drawing, a new SVG in `crates/ui/assets/icons` (generator: project doc `icons/gen_icons_techniques.py`), and the new value in `format.rs` and its `format_shape.txt` (after the first release it needs a new `revision`). Notes that need the tab solver to re-run report them in `Applied::affected`. Derived display data (let ring tails) is computed from the project each frame, never stored. Waves and brackets over staff and tab go through `note_grid::paint_technique_marks`.

## Playback sound
`core::perform::performance` alone decides what is played (anything else that needs the sound, such as a MIDI export, should use it too; the notation exports read the staff layout); `PlayedNote` stays free of synth specifics so another backend can replace the synth. Its `auto_vibrato` flag is a listening aid only: it is never stored on notes, and anything but playback passes `false`. All Karplus-Strong specifics live in `audio/src/synth.rs`, which the engine drives only through `NoteSynth`'s `set_*`, `seek`, `release_all`, `reset` (silence, once the output has faded out) and `render`. The loop delay is cubic-interpolated because it moves during bends (an allpass would click); changing the string filter means updating the tuning compensation in `delay_length`. The presets are one table: tune them by ear with the `synth_presets` demo and keep their loudness comparable. In the app the performance is cached and debounced (`Session::poll_performance`), never rebuilt per frame.

## Decoding and dependencies
Saved projects store times relative to the decoded audio, so no decoder or dependency change may shift its start. The fixtures in `dev/tests/fixtures/align` guard it; for a decoder upgrade, also compare old and new output on every format, truncated files included. Take APIs from the locked sources (`~/.cargo/registry/src`), not memory. `resvg` stays on the version `egui_extras` uses (a newer one adds a second copy), so being listed as outdated is expected.

## Colour maps
`LUT/*.svg` is the only definition of the palette colours; don't copy stops into code (tests included). The shipped files are also compiled into `analysis` (`BUILTIN_FILES`), so editing them changes the built-ins, and a build fails without them.

## Harmony analysis
`analysis::harmony` is tuned by measurement, not by ear: run the `harmony_eval` demo against ground truth (hand-placed project, chord chart or timestamped labels) before and after any change to its constants, on several recordings of different styles, as a gain on one often loses on another. The synthetic tests only guard the basics: they stayed green through large losses and gains on real audio. Ground truth and audio for this stay outside the repo, and nothing about the material used (titles, charts, timings) goes into code, tests, docs or commit messages.

Measures change only in "Edit measures" (or on an explicit import or undo): a new control that edits them goes behind `Session::edit_measures`.
A tempo range or hint limits the bars fitted, not every `tempo_curve` reading: each beat is snapped to its onset afterwards.

## Tests and demos

Every test, example and CLI tool lives under `dev/`, which can be deleted without touching the product:
- `dev/demos` (crate `fretscribe-demos`): `cargo run --release -p fretscribe-demos --example <name>`.
- `dev/tests` (crate `fretscribe-tests`): integration tests (public API only), one target in `tests/it/` (add a `mod` line to `main.rs` for a new file); `cargo test --release -p fretscribe-tests`.
- `dev/tests/unit/<crate>/<module>.rs`: the unit tests. Each file is a child module of the module it tests, declared there as `#[cfg(all(test, dev_tests))] #[path = "../../../dev/tests/unit/<crate>/<module>.rs"] mod tests;` (adjust the `../` count). Test-only helpers that need private access are child modules too (`test_support`, `testkit`). The shared `build.rs` at the root (`build = "../../build.rs"` in a crate with unit tests) sets cfg `dev_tests` only if `dev/tests/unit` exists, so without `dev/` nothing refers to the missing files.
- Fast loop: `cargo check -p <crate>` / `cargo test --profile fast-test -p <crate>` (release optimisation, incremental, no debug info: a rebuild after a one-line change in `core` is seconds, not minutes). Run the full `cargo test --release --workspace` and `cargo clippy --workspace --all-targets` once before committing. Editing a unit test under `dev/tests/unit/<crate>/` recompiles that crate. Optional, not set up: `cargo-nextest` (faster test runs), `sccache` (shared compile cache for cold builds).
- Fresh container (empty `target/`, ~7 min cold build on 2 cores): `apt-get install -y libasound2-dev pkg-config` (else `alsa-sys` fails), then start `cargo test --profile fast-test --workspace --no-run` before reading prompts or planning, and poll it only when a build is needed; skip it when the session needs no compilation. Use `--profile fast-test` for every build and test so that one warm-up serves them all (clippy and `--release` keep their own caches: run them once at the end). Run long cargo jobs as `setsid nohup bash script.sh > log 2>&1 < /dev/null &` and poll the log: plain background jobs die when the session is compacted or resumed. For a multi-step task keep a short progress file (done, next, measurements) in the repo, pushed after every commit, so a resumed session doesn't re-derive the state.
- Proving `dev/` is deletable: move it out of the repo and drop `"dev/*"` from `members` (never `git stash`, it restores the deleted folder), build, then restore both and `git checkout Cargo.lock`.
- A shallow single-branch clone has no tracking ref for a pushed branch (the stop hook then reports phantom unpushed commits): after the first push run `git config remote.origin.fetch '+refs/heads/*:refs/remotes/origin/*'` and `git fetch origin`.
- Every folder directly under `dev/` is a workspace member and needs a `Cargo.toml`: other files go inside one of the two crates.
- `dev/demos` and `dev/tests` declare what their examples and tests use under `[dev-dependencies]` (newer cargo versions warn about unused `[dependencies]`).
- Export (`crates/export`): both formats are written from one `Score` built from `staff::layout`, so durations are the sheet's own (never recomputed). The `guitarpro` crate writes GP5 text fields without the byte-length prefix (tempo name, page setup) which TuxGuitar mis-reads as garbage: `gp5.rs` pre-fixes them, and a new GP5 field must be checked the same way. The export form offers GP5 (`.gp5`) or GP (`.gp`, the Guitar Pro 7+ zip of GPIF XML, written by our own `gpif.rs`, mirroring a Guitar Pro 7 file: the crate's `write_gp` lacked the header, Staves/Sounds and string numbering Guitar Pro requires and was not openable; templates in `gpif/*.xml`, `BinaryStylesheet` omitted): the byte-length prefix is a GP5-only fix (`.gp` text is CDATA XML). Bend units, dead-note and brush property names are from memory, not yet confirmed in Guitar Pro 7/8. GP5 has no double dots (`single_dots`). A GP bend graph covers its own beat only (Guitar Pro 7 gives a tie a bend of its own otherwise): each beat of a tied bend chain has its own graph. To validate a GP5, read it with TuxGuitar's own `GP5InputStream` (jars from the 1.6.x linux tarball, a 20-line Java harness) and PyGuitarPro; a MusicXML with `xmllint --schema` on the 4.0 XSD.
- Import (`crates/import`): both readers fill one private `Score` of written notes per bar; `Score::build` is the only place that maps it onto the model (bar modes, tie merging, bend chains, graces, slide/legato links, tab placement). The export and the import share their tables (`notation`: `Base::value/name`, `Duration::file_ticks`, `tab::file_string`, `node_semitones`, `BEND_POSITIONS`): change a mapping once, and keep `dev/tests/tests/it/import.rs`'s repeated round trips (`busy()`) green, they are what catches drift. Gotchas: a bend chain is stored on one fret (its lowest note's), as `assign_tabs` does, and goes on only through explicit Tie links (never inferred from contiguity; the export dissolves those ties into chain steps, the import writes them back); links start at the END of a chain and on grace notes (GP grace transition, MusicXML notations), both must be written and read; GP bend graphs are per beat (a bend note bends over its whole length, the next holds) and the import reads their first and last levels (positions rounded to twelfths of a chain shrink it at every round trip); a dead note has no pitch in a file (it sounds as its string and fret); ties are merged on import, a tied continuation without a string continues the open note of its pitch. `import::place` is the one way notes go into an existing project (Replace / Append, undoable as one edit). Files are bounded (`MAX_BYTES`, `MAX_MEASURES`, XML node and unzip caps) and the GP reader runs under `catch_unwind`.
- Product code never depends on `dev/`, and a new test, demo, example or export test always goes there.
- Tests don't cover the real output path: on Linux without a sound card, run the `play` demo with a throwaway `HOME` whose `.asoundrc` is `pcm.!default { type null }`.
- Cloud sessions can't run the Windows check: the `windows-gnu` standard library download is blocked.
- A cloud clone may only track `main`, so a pushed branch looks unpushed: `git remote set-branches --add origin <branch> && git fetch origin <branch>`.
- Audio tests need no device (`Player::headless`, `NoteSynth::render_offline`); signal helpers (tone amplitude, pitch, RMS, `played`) are in `dev/tests/unit/audio/testutil.rs`.
- Headless widget tests that click icons or text need `theme::install_fonts` and `kit::install` (else an image error label covers the buttons), `tooltip_delay = f32::INFINITY` and a roomy `screen_rect` (a tooltip can cover the target). Send `Event::ModifiersChanged` only when modifiers matter (every frame, it keeps repainting), and images decode on another thread: wait before asserting that a view is idle.
- Running the app under Xvfb (building it needs `libasound2-dev`; use the release binary, a first debug build is very slow): there is no window manager, so `xdotool windowfocus` before typing, and file dialogs cannot open (they read as cancelled); use a throwaway `HOME`, or the autosave recovery dialog opens on later runs. The binary takes a project path: the `demo_project` demo writes one to open. `WINIT_X11_SCALE_FACTOR` sets the display scale (check layout at 1, 1.25, 1.5 and 2). Send the pointer move and a wheel notch as separate `xdotool` commands: chained, the notch can arrive twice.
- After moving `dev/` away and back with `mv` (old timestamps), cargo may keep a stale `build.rs` result and skip the unit tests: `touch dev/tests/unit`.
- `SnapGrid::new(&[])` returns the default grid. The "None" grid is `SnapGrid { divisions: Vec::new() }`.
- To drop `dev/`: delete it and remove `"dev/*"` from `members` in `Cargo.toml` (cargo rejects a glob that matches nothing).
- Repeats (`core::repeat`): the grid is linear; copies (`repeat_of`, `repeat_pass`) hold no notes and every edit runs on the source project. The views and the playback read `Session::shown` (`expand()`, rebuilt in `refresh_model`), so copies need no drawing code: pointer times are folded to the source with `repeat::fold` (anchor kept while no gesture runs) and note ids go back through `Session::source`. Show numbers with `display_number`, never the index. Export lays out the expanded project and drops copy bars in `write_repeats`; import lays bars out in playback order (`Score::unroll`) and turns later occurrences into copies (`copy_later`, validated or left expanded).
- Bar lines are one line from the header to the tab's bottom, in `grid::bars_painter`'s layer (Middle: above the panels, below popups; Foreground layers would cover popups). Anything that must sit under them (dimming in Edit measures, the sheet/tab separator) is painted into that layer first, anything that goes with them (repeat lines) after. Sheet and tab draw no measure lines of their own. They take mouse input only in Edit measures mode, which locks notes, chords and keys.
- `rustfmt.toml` (stable options only: long lines, `Max` heuristics): run `cargo fmt` before committing; the whole code base is formatted with it.
