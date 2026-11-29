# Contracts between crates

Only what other crates or the app rely on and the signatures don't say. The code is the truth for APIs. Theme, icons, widgets and layout: THEME_CONTRACT.md; coding rules and gotchas: CONVENTIONS.md.

A change to a contract adds a dated entry at the end; when condensing, fold it into the sections above and correct superseded text.

## core

**Time and model**
- `TimePos { measure, tick }` in whole ticks (`TICKS_PER_BEAT` = 48: every straight division to 1/64 and triplet to 1/64T is whole); positions from seconds round to the nearest tick. Convert through `TempoMap`. Project files from before ticks do not load.
- A `SnapGrid` with no division ("None") snaps nothing, neighbouring notes included; `min_subdivision_beats` is then `MIN_PIECE_BEATS`, also the `step_on_grid` step. `grid_lines` and `snap_to_pos` still use quarters.
- `Project::notes` is sorted by id (new ids are max + 1). Link and grace positions come from `Project::note_times()`.
- Any code that places notes calls `Project::resolve_overlaps(placed)` inside the same undo step: same-pitch notes never overlap (placed notes win; others are cut, split, or removed under `MIN_PIECE_BEATS`; an overlapped grace note is removed). It first runs `tie_links`. `notes_scratch()` (notes and grid, no tracks) is for previews.

**Measures**
- `set_tempo` / `set_time_sig` (free functions, used by auto tempo) change all following measures and skip locked ones; `set_tempo_scoped` / `set_time_sig_scoped` take a `Propagation`.
- A locked measure refuses tempo, signature, auto-fit, barline moves on either side, split, merge and delete (`EditError::MeasureLocked`); `is_anchored` includes `locked`. `cover_audio` keeps locked measures.
- Auto-fit (`auto_fit`, `set_auto_fit`) only moves barlines, never tempos; a barline touching a locked measure stays. Moving a measure's start by hand clears its `auto_fit` flag.

**Links, grace notes, techniques**
- At most one outgoing and one incoming link per note. `Technique` (one per note) covers slide, bend, tie, palm mute, dead and the harmonics; `vibrato` is a separate flag, refused only by dead notes. Dead and harmonic notes take no link (`check_link`, which every link path uses). A slide, bend or tie lives in the source's `technique`, replacing what it had; legato is stored on the destination.
- When A links to B, `A.end == B.start`; `tie_links(touched)` restores this after edits and drops links that no longer fit. Exception (`ties_end` is false): an on-the-beat grace note (`Appoggiatura`) keeps its own length.
- `LinkType::Tied` needs equal pitches (adjacent unless the source is on-the-beat) and no grace source. `Legato` needs one string for both and adjacent notes. A bend spans 1-4 semitones.
- Grace kind is its placement: `Acciaccatura` ends where its main starts, `Appoggiatura` starts with it. A grace note joins the note that follows it, so of several on-the-beat ones only the first can keep a legato or slide. Grace notes and their mains may be dead.
- `LinkType::Dashed` is for grace sources only and stores nothing: renderers derive it from `grace_target_of`. `link_of` returns the real link, else the dashed one.
- Let ring is a per-measure flag; the ring tails (`ring`) are derived, never stored.

**Undo and files**
- `ProjectEdit` is a delta. Undoable: notes, measures, tracks, `source_track`, tuning, capo, `reference_hz`. The live track fields (`volume`, `muted`, `solo`, `spectrogram_collapsed`) are never restored, so **the app re-sends track state to the player after every undo/redo**.
- A diverged history is cleared (`UndoStack::undo/redo` return `None`; `take_diverged` lets the app say so). `UndoPolicy` thins old entries. `ProjectFile::history` is optional (autosave carries it); `from_saved` never fails, it keeps the newest run that replays.
- `UiState` is saved with the project, not undoable; every field has a serde default and unknown fields are ignored, so adding or dropping one needs no version bump. `sanitise` (run by `from_json`) clamps values; `LEVELS_MIN_GAP`, `GAMMA_RANGE`, `Q_RANGE` live here. An unknown `synth_preset` is kept and plays as the default. `auto_vibrato` is a listening aid.
- `Track::audio_rel_path` (relative to the project file) is tried before `audio_path`.
- `perform::performance` defines what is played, in project time without the reference pitch; anything else that needs it (a MIDI export) consumes it with `auto_vibrato = false`.
- `testkit` lives in `dev/`, behind the `test-support` feature.

## audio
- `signalsmith-stretch` needs a C++ toolchain and libclang (used only by `stretch.rs`). Decodable formats are the `symphonia` features in the workspace manifest.
- Tracks are installed only with `Player::set_prepared_tracks` (project time; wrong sample rate is `AudioError::RateMismatch`). Audibility follows `core::audible_tracks`.
- The guitar focus filter is a listening aid on the track sum, before the synth, never applied to analysis. Call `set_focus_context(tuning, capo)` on open and on every tuning or capo change, undo included.
- `read_tags` never fails.

## analysis
- `Spectrogram`: row 0 is the lowest pitch, frame `i` is centred at `i * hop_sec`; the row grid is relative to A4 = 440 Hz, and `row_to_midi` / `midi_to_row` take the `PitchRef`. `render_rgba` puts the highest pitch in image row 0. Dropping the stream receiver cancels a computation.
- `WaveformPyramid::peaks` returns exactly the requested columns, silent outside the audio. `waveform` also holds the colouring constants the UI shares.
- Colour maps are SVGs: the shipped `LUT/` files are embedded (`BUILTIN_FILES`; `Lut::builtin()` is Heat), and `discover_luts` reads more from disk.
- `beatfit`, `sync`, `pitchref` and `notes` are not re-exported at the root. `envelope_input` is `None` unless the track is used for beats. Auto-fit callers pass `KeepAudioPosition`.
- `sync::estimate_offset` wants both signals at one rate (`project_time = audio_time + offset_sec`) and takes about 300 MB for two 3-minute tracks. `pitchref` only estimates: cents from the 440 grid in -50..=50, so a capo or semitone shift reads about 0.

## notation
- Tab: `assign_tabs*` take `&NoteTimes`; indices refer to the passed slice. The app calls `assign_tabs_ranges` after a note edit (`Effect::Edit::affected`) and `assign_tabs` on open and on tuning or capo changes. Locked notes are never rewritten. Slide, bend and legato chains share one string. Open strings cost 0.75 of the fret distance. Stored frets are absolute (the capo shifts the open pitch). String labels: the top string is lowercase.
- Staff: `staff::layout` is pure, rerun after any edit. `StaffNote::step` is the WRITTEN pitch (0 = bottom line E4, guitar octave applied). 24 ticks per quarter; each quarter picks its best grid division (straight wins ties); rests are derived and never cross a main beat; grace notes take no time.

## ui

**Shared geometry and input**
- Timeline x = 0 is the right edge of the header column (`LANE_HEADER_WIDTH`). In staff and tab views `x = left + timeline_offset + TimelineView::sec_to_x`. Sheet and tab draw notes at `NoteGrid::x` (a visual nudge only: playhead, bars and click-to-seek use exact time).
- `TimelineView` stays in project time: a lane's spectrogram and waveform are shifted by the track offset, notes never are. `LaneSource` works in the track's own audio time.
- Lane geometry is in whole physical pixels: one strip is `tracks::strip_pitch_px(ppp)`; pass the same value as `NavContext::strip_pitch_px`.
- Raw pointer reads in lanes use the visible part (`LanePointer::visible`, `SourcePointer::visible`).

**Navigation**
- `ViewController::run`, once per frame, is the only thing that advances the view; widgets read `current`. The app runs it first, on the previous frame's `NavRegions`, and sets `zoom_with_keyboard = false`. `NavRegions::grid` is the timeline column only, `lanes` the scrolling timeline area.
- Alt + wheel over the lanes arrives as `ViewController::wheel_rows`, passed to `TrackLanes::wheel_rows`. A widget over the lanes keeps the plain wheel with `nav::own_plain_wheel` (`kit::wheel` does). The pitch range is always shown in full. Feel constants: `nav/tuning.rs`.

**Widgets**
- `spectro`: build one `NoteScene` per frame (`SpectroOutput::scene`, shared with `draw_notes` and hit tests). Link points are hit-testable only on the hovered note (normally last frame's). The left edge of an on-the-beat grace note hit-tests as that of the note it covers. Bump the texture cache `revision` when spectrogram data changes in place. Drags on the pitch ruler navigate; helper lanes only seek.
- `TrackEvent`: `OffsetDragBegan` / `OffsetDragEnded` (or `OffsetDragCancelled`) bracket one undo step; `OffsetChanged::move_notes` (source track only) means the app applies `core::shift_track`.
- `note_editor`: `NoteEditor::handle(env, input) -> effects` is pure (`collect` builds the input from egui). `Effect::Edit { edit, merge, affected }` goes on the undo stack, then re-tab `affected`; `Effect::SnapGrid` is stored by the app. While `in_mode()` (grace entry), keys go to the editor. Clipboard and let ring actions are handled by the editor (`action::apply` ignores the clipboard ones).
- `Keymap`: one default table, overridable by `keymap.json` (the app picks the path and shows load errors); Esc, clipboard events and undo/redo are fixed.
- `tab_view`: the app owns `TabViewState`, applies edits with `tab_view::apply` / `apply_tuning` (one `ProjectEdit` each) and shows the view before the note editor collects keys (it consumes Up/Down/Tab while the pointer is over it). `tab_view::panel_height` animates the sheet & tab panel down to `TOOLBAR_HEIGHT`; `notation_tools` is its header-column panel.
- Click to seek: widgets report `SeekRequested`, and the app also seeks on unclaimed timeline clicks. A click on a note never seeks.
- `GridOverlay::with_header` draws the measure header; its editing events carry the notes policy (Alt inverts it).
- Fonts and icons: `kit::install` (SVG loaders), `theme::install_fonts` and `staff_view::install_fonts` (bundled Bravura, with its licence) at start-up.
- `toolbar_layout` is pure: where the toolbar groups go for a window width, given each group's width.

## app
- Library `fretscribe_app` plus the `fretscribe` binary; projects are `.fretscribe`.
- `Settings` (app-wide) includes the undo policy and the toolbar arrangement (`Session::toolbar` mirrors it; the shell saves it on change).
- The performance is cached and debounced (`Session::poll_performance`, `PERFORMANCE_DEBOUNCE`) and `player_sync::full_sync` takes it; the synth mix is 0 while the synth is off, the volume is kept.
- Spectrograms are recomputed in the background when Q changes (`Session::q_changed`). Beat-fit results (`fits::FitStore`) last for the session only.
- The built-in colour maps are always listed; a changed disk copy shows as `<name> (Custom)`.

## 2026-11-29: tabs and title bar (prompt 21a)
- `ui::tabs::TabList<T>` holds the tab rules (ids never reused, never empty, neighbour selection, reorder). `close` on the last tab keeps it and returns `Close::Last`: the host closes the app. `others` / `right_of` list tabs to close one by one, so the host can ask about each.
- `ui::title_bar::show` (before any other panel) draws the title row for a window built with `title_bar::decorate`: tabs in, `TabEvent`s out, the host owns the list. It takes Ctrl+N/W, Ctrl+(Shift+)Tab and F11 itself, and sends the window commands (including the title, `<tab> - <app>`, and `Close` from the caption button: intercept `close_requested` to veto).
- Needs `kit::install`; `ui` now enables `egui_extras`' `image` loader. Platform differences are all in `title_bar/platform.rs`.
- `dev/demos/examples/wintab_demo.rs` is its throwaway host.

## 2026-11-29: egui / eframe 0.37 (needed for the undecorated window's shadow on Windows)
- Needs Rust 1.95 or later. eframe keeps the `glow` renderer (`default-features = false`; 0.37 would default to wgpu).
- Widgets that draw panels take `&mut Ui` (`title_bar::show` and the app's views included).
- egui now blends translucent colours in gamma space, which darkens `from_rgba_unmultiplied` / `from_white_alpha` compared with 0.31: translucent paints are written as `from_rgba_premultiplied` to keep their look. Pick new ones the same way, from the screen.
- `kit::popup` is an `egui::Popup`; open it with `Popup::toggle_id`. Context menus now close on any click inside: don't put widgets in one that must stay open.
- `kit::wheel` reads `Event::MouseWheel` and removes it.
- F11 re-sends `Decorations(false)`: egui-winit only re-evaluates the Windows shadow there.
- The demos' screenshot flags share `dev/demos/examples/shared/mod.rs`.

## 2026-11-29: title bar tab arrows and Windows 10 border
- When tabs no longer fit at their minimum width, arrows flank the strip: one tab per click, continuous while held.
- Windows 10 only (build < 22000, read once from `cmd /c ver`): the bar paints the left, right and bottom borders (`theme::WINDOW_BORDER`) over the outer physical pixel, because winit's shadow client area covers them. The bottom one sits one pixel up: the last row is off the window.
