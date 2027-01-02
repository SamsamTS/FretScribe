# Contracts between crates

Only what other crates or the app rely on and the signatures don't say. The code is the truth for APIs. Theme, icons, widgets and layout: THEME_CONTRACT.md; coding rules and gotchas: CONVENTIONS.md.

A change to a contract adds a dated entry at the end; when condensing, fold it into the sections above and correct superseded text.

## core

**Time, notes and measures**
- `TimePos { measure, tick }` in whole ticks (`TICKS_PER_BEAT` = 48: every straight division to 1/64 and triplet to 1/64T is whole); positions from seconds round to the nearest tick. Convert through `TempoMap`.
- A `SnapGrid` with no division ("None") snaps nothing, neighbouring notes included; `min_subdivision_beats` is then `MIN_PIECE_BEATS`, also the `step_on_grid` step. `grid_lines` and `snap_to_pos` still use quarters.
- A note-editor edit carries the cycling action it came from (`Effect::Edit::cycle`): consecutive steps of the same one are one undo step (no time window).
- The grid only snaps: drawing and resizing allow any length down to `MIN_PIECE_BEATS` (`snap_resized`, the note editor's draw plans, keyboard resize).
- `Project::notes` is sorted by id (new ids are max + 1). Link and grace positions come from `Project::note_times()`.
- Any code that places notes calls `Project::resolve_overlaps(placed)` inside the same undo step: same-pitch notes never overlap (placed notes win; others are cut, split, or removed under `MIN_PIECE_BEATS`; an overlapped grace note is removed). It first runs `tie_links`. `notes_scratch()` (notes and grid, no tracks) is for previews.
- `set_tempo` / `set_time_sig` change all following measures and skip locked ones; the `_scoped` forms take a `Propagation`. A locked measure refuses tempo, signature, barline moves on either side, split, merge and delete (`EditError::MeasureLocked`); `is_anchored` includes `locked`; `cover_audio` keeps locked measures.
- `Project::ignored_head`: a leading measure that audio covers for no more than a beat and that holds no note has no number and is skipped by import and by GP/MusicXML export (still stored: the history holds whole grids).
- `Project::harmony` holds only what the user entered (barline `pins`, `chord_edits`, `key_edits`, in source-track audio time); analysed values are never saved. `analyse_tempo` / `analyse_sig` (the toolbar's analysis fields) are saved, not undoable.

**Links, grace notes, strokes, techniques**
- At most one outgoing and one incoming link per note. `Technique` (one per note) covers slide, shift slide, bend, tie, palm mute, dead, harmonics, tap, slap and pop; `vibrato` (refused by dead notes) and `ghost` are separate flags. A slide, bend or tie lives in the source's `technique`, replacing what it had; legato is stored on the destination. Every link path uses `check_link`.
- Harmonic notes take no link. A dead note takes slide links only, as a mark (never dead to dead): it keeps `Technique::Dead` with `link_to` alone, also after `unlink`, and playback does not join it.
- When A links to B, `A.end == B.start`; `tie_links(touched)` restores this after edits and drops links that no longer fit. Exception (`ties_end` is false): an on-the-beat grace note (`Appoggiatura`) keeps its own length.
- `LinkType::Tied` needs equal pitches (adjacent unless the source is on-the-beat) and no grace source. `Legato` needs one string and adjacent notes. Notes on different strings can be linked when one string holds them: writing the link moves the chain there (bent chains are left to the tab solver). A bend spans 1-6 semitones (`MAX_BEND_SEMITONES`).
- A bend chain goes on only through an explicit Tie link (destination -> next bend source), never by contiguity.
- Grace kind is its placement: `Acciaccatura` ends where its main starts, `Appoggiatura` starts with it. A grace note joins the note that follows it, so of several on-the-beat ones only the first can keep a legato or slide. Grace notes and their mains may be dead. `note_to_grace` / `grace_to_note` convert both ways; `flip_grace_timing` moves the main's start, never the grace note.
- `GraceKind::PreBend`: a one-tick grace at the main's start holding the fretted pitch; no link, never played (`is_timed()` is false: a move changes only its pitch).
- `LinkType::Dashed` is for grace sources only and stores nothing: renderers derive it from `grace_target_of`. `link_of` returns the real link, else the dashed one.
- Brush stroke (`GraceKind::{StrokeDown, StrokeUp}`, `on_beat`): a chord `n1..nk` in strum order, `nk` the main, the others `grace_of` it. Stored times are sounding times. `Note::grace()` excludes strokes (`Note::stroke()`), so stroke notes ring, play, link and are placed as ordinary notes; notation sees the plain chord at `chord_onset` (`collapse_strokes`, which also gives link order). `repair_strokes` keeps a stroke valid after deletes; strings are re-dealt by pitch when a stroke is made or reversed. `resize_stroke` changes the common duration (or the common end, for the last note); start edges are fixed.
- Let ring is a per-measure flag; the ring tails (`ring`) are derived, never stored.

**Copied measures** (`core::repeat`)
- `Measure::repeat_of` names the real, earlier measure a copy plays; a copy holds no notes. Real measures are numbered along the grid, copies show their source's number.
- `copy_measures`, `expand_copies` and `clear_measures` edit them; `delete_source_measure` says what becomes of the copies. `expand` writes the copies out, `fold` maps a time in a copy to its source. Split and merge refuse copies and sources.

**Undo, files and playback**
- `ProjectEdit` is a delta. Undoable: notes, measures, tracks, `source_track`, tuning, capo, `reference_hz`; only changes to these mark a project unsaved. The live track fields (`volume`, `muted`, `solo`, `spectrogram_collapsed`, audio paths) are never restored, so **the app re-sends track state to the player after every undo/redo**; all but the paths stay out of the project file.
- Every other change to the undoable values must be inside the undo step it follows (as `Session::push_note_edit` does with tab inference), or the history diverges and is cleared (`take_diverged` lets the app say so). On open the app only gives tabs to notes without one.
- `UndoPolicy` thins old entries. `ProjectFile::history` is optional and discarded by a lossy load; `from_saved` never fails, it keeps the newest run that replays.
- `UiState` is per-project state outside the project file (`state/<project_id>.json`), not undoable. `fit_to` makes a stale or copied one match the project; `apply_mix` / `capture_mix` move the live track fields; `read_over` reads it, and the settings, field by field over a base. `synth_solo` mutes every track and is exclusive with their solos.
- Format rules: CONVENTIONS.md "Saved files". When `ProjectFile::lossy` is set the original must not be overwritten. `Track::audio_rel_path` (relative to the project) is tried before `audio_path`.
- `perform::performance` defines what is played, in project time without the reference pitch, for sound only (notation exports read the staff layout). An `Appoggiatura` sounds where written and delays its main note; a shift slide ends its note and picks the destination again; ghost notes play at `ghost_velocity`.

## audio
- `signalsmith-stretch` needs a C++ toolchain and libclang (`stretch.rs` only). Decodable formats are the `symphonia` features in the workspace manifest.
- Tracks are installed only with `Player::set_prepared_tracks` (project time; wrong sample rate is `AudioError::RateMismatch`). Audibility follows `core::audible_tracks`.
- The guitar focus filter is a listening aid on the track sum, before the synth, never applied to analysis. Call `set_focus_context(tuning, capo)` on open and on every tuning or capo change, undo included.
- `read_tags` never fails.

## analysis
- `Spectrogram`: row 0 is the lowest pitch, frame `i` is centred at `i * hop_sec`; the row grid is relative to A4 = 440 Hz, and `row_to_midi` / `midi_to_row` take the `PitchRef`. `render_rgba` puts the highest pitch in image row 0. Dropping the stream receiver cancels a computation.
- `WaveformPyramid::peaks` returns exactly the requested columns, silent outside the audio. `waveform` also holds the colouring constants the UI shares.
- Colour maps are SVGs: the shipped `LUT/` files are embedded (`BUILTIN_FILES`), `discover_luts` reads more from disk.
- `beatfit`, `sync`, `pitchref` and `notes` are not re-exported at the root. `envelope_input` is `None` unless the track is used for beats.
- `sync::estimate_offset` wants both signals at one rate (`project_time = audio_time + offset_sec`) and takes about 300 MB for two 3-minute tracks. `pitchref` only estimates cents from the 440 grid (-50..=50), so a capo or semitone shift reads about 0.
- `harmony`: `analyse_harmony` (beats, chord and key with confidence, downbeats, meter) for new projects; `analyse_chords` on known beats (the session reruns it when beats, source track or reference pitch change). Setting the meter changes the beats, not only the bar phase. Measures stay where measured; their stored tempo is the song's or run's steady one.

## notation
- Tab: `assign_tabs*` take `&NoteTimes`; indices refer to the passed slice. The app calls `assign_tabs_ranges` after a note edit (`Effect::Edit::affected`) and `assign_tabs` on tuning or capo changes (on open, only to fill missing tabs). Locked notes are never rewritten. Slide, bend and legato chains share one string; a pre-bend and its main share a bend class. Open strings cost 0.75 of the fret distance. Stored frets are absolute (the capo shifts the open pitch). String labels: the top string is lowercase.
- Staff: `staff::layout` is pure, rerun after any edit. `StaffNote::step` is the WRITTEN pitch (0 = bottom line E4, guitar octave applied). 24 ticks per quarter; each quarter picks its best grid division (straight wins ties); rests are derived and never cross a main beat; grace notes take no time; `StaffEvent::arpeggio` carries a brush stroke.
- `merge_bends` (default on): a Bend link whose landing note does not bend on becomes one staff note with an arrow (`StaffLayout::bends`); the tab keeps both. Ties touching a bend or changing pitch are never merged into one sustained note.

## export, import
- Export: one private `Score` from the project and `staff::layout` (no re-quantising), written as MusicXML, GP5 or `.gp` (`export_guitar_pro` follows `gp_format`); `known_losses` lists losses without building. `ExportOptions` is serde with defaults; its choices are never read from the view.
- Import: MusicXML and Guitar Pro (3-5 and `.gp`) into a `Project` without audio; `place` puts them into an open project (Replace / Append).
- Format details and gotchas: CONVENTIONS.md "Export and import".

## ui

**Geometry and input**
- Timeline x = 0 is the right edge of the header column (`LANE_HEADER_WIDTH`). In staff and tab views `x = left + timeline_offset + TimelineView::sec_to_x`; notes are drawn at `NoteGrid::x`, a visual nudge only (playhead, bars and click-to-seek use exact time).
- `TimelineView` stays in project time: a lane's spectrogram and waveform are shifted by the track offset, notes never are. `LaneSource` works in the track's own audio time.
- Lane geometry is in whole physical pixels: one strip is `tracks::strip_pitch_px(ppp)`, also `NavContext::strip_pitch_px`. Raw pointer reads use the visible part (`LanePointer::visible`, `SourcePointer::visible`).
- `ViewController::run`, once per frame, is the only thing that advances the view; widgets read `current`. The app runs it first, on the previous frame's `NavRegions` (`grid`: timeline column only; `lanes`: scrolling area), with `zoom_with_keyboard = false`. Alt + wheel over lanes arrives as `wheel_rows`; a widget keeps the plain wheel with `nav::own_plain_wheel`. Feel constants: `nav/tuning.rs`.
- Click to seek: widgets report `SeekRequested`, the app also seeks on unclaimed timeline clicks; a click on a note never seeks. Track seeks go through `Session::seek_snapped` (overview snap toggle, Alt inverts).
- Alt: inverts snapping for region edges and seeks, disables sync snapping on offset drags, inverts the note policy on grid drags, and hides the notes while the editor is idle or drawing (`alt_hides`): no note input or draw then, and a right-drag edits the region.

**Widgets**
- `spectro`: one `NoteScene`, cached in `SpectroCache` (bump its `revision` when spectrogram data changes in place; the texture spans 3 windows). The host paints `SpectroOutput::notes` (also carried by the lanes' outputs). Boxes under the cursor readout come from `SpectrogramView::info` / `TrackLanes::info` (`NoteEditor::draw_info`); `highlighted` draws more notes as hovered (`NoteEditor::marquee_hits`, with their copies). The left edge of an on-the-beat grace note hit-tests as that of the note it covers. Drags on the pitch ruler navigate; helper lanes only seek.
- `TrackEvent`: `OffsetDragBegan` / `OffsetDragEnded` (or `Cancelled`) bracket one undo step; `OffsetChanged::move_notes` (source track only) means the app applies `core::shift_track`.
- `note_editor`: `NoteEditor::handle(env, input) -> effects` is pure (`collect` builds the input). `Effect::Edit { edit, merge, affected }` goes on the undo stack with the re-tab of `affected` folded in; `Effect::SnapGrid` is stored by the app; the clipboard is the system's (`CopyText`, `RequestPaste`, `PasteText`; versioned JSON, rejected whole if unrecognised). While `in_mode()` (grace entry), keys go to the editor. `Env::shown` (the repeat-expanded project) lets a marquee catch copies; it selects their sources.
- `Keymap`: one default table, overridable by `keymap.json`; Esc, clipboard events and undo/redo are fixed. The plain key or button adds or cycles, every cycle ending with off; Shift is the secondary action (`ActionButton::shift_action`). Exceptions: L (Shift+L unlinks), G (Ctrl+G reverses), Ctrl+I (propagates let ring).
- `tab_view`: the app owns `TabViewState`, applies edits with `tab_view::apply` / `apply_tuning`, and shows it before the editor collects keys (it consumes Up/Down/Tab under the pointer). Neither it nor `TrackLanes` keeps preferences (`TabPrefs`, `LaneOptions` go in and out).
- `GridOverlay::with_header` events carry the notes policy.
- Start-up: `kit::install`, `theme::install_fonts`, `staff_view::install_fonts` (bundled Bravura and its licence).
- `tabs::TabList<T>`: `close` keeps the last tab (`Close::Last`: the host quits); `others` / `right_of` only list. `title_bar::show` goes before any other panel in a window built with `title_bar::decorate`; it takes Ctrl+N/W, Ctrl+(Shift+)Tab, F11 and sends the window commands (veto `Close` through `close_requested`).
- `toolbar_layout` is pure.

## app
- Library `fretscribe_app` plus the `fretscribe` binary; projects are `.fretscribe`. Instance rules: `tabs`, `instance`.
- `Settings` is the only live copy of app-wide preferences (`Session::prefs` / `prefs_mut`); the shell's throttle writes what changed, as with `Session::due_state`. Every write or removal of an autosave, state or settings file goes through the one `writer::Writer`; `sync` before reading one back.
- The performance is cached and debounced (`Session::poll_performance`), taken by `player_sync::full_sync`; synth mix is 0 while the synth is off, the volume is kept.
- Spectrograms are recomputed in the background when Q changes. Analysis results are cached with their inputs (`Session::analyses`).
- Measures change only in "Edit measures", or by import or undo.
- `Session::shown` is the repeat-expanded project the views and playback read.
- The built-in colour maps are always listed; a changed disk copy shows as `<name> (Custom)`.
- `UndoStack` tracks the last saved state (`mark_saved`, `saved_entry`); changes made outside the history call `forget_saved`.

## 2027-01-01: note editor actions during a gesture
- While a gesture or mode is on, `Input::Action` never acts on the selection: the link keys (B, S, H, L) and X change what is being made, other actions do nothing.
## 2027-01-01: a repeat close the last pass would skip
- With more than two plays, `repeat::compact` never closes on an ending the last pass skips: the following measure is written as that pass's ending (`None` when there is none, or it opens a repeat).

## 2027-01-01: repeat edits keep the music after them in place
- `set_pass` and `add_ending` take an `Option<RepeatOverlap>` and fill the next empty measure instead of inserting one; `set_pass(off)` and `remove_ending` leave an empty measure at the section's end. With no empty measure in the way out, edits fail with `EditError::RepeatConflict` (now with `can_overwrite`), or `NoRoom` when the repeat ends the grid.
- `repeat::compact(measures, limit)` always returns a score: the passes it cannot repeat are among the entries, as plain copies. `display_numbers` counts them.
- `GridEvent::apply` takes the answer to a conflict; `RepeatEndChanged` lost its `overlap` field.

## 2027-01-02: copies replace passes and endings
- `Measure::{repeat_start, repeat_end, repeat_pass}`, `set_pass`, `add_ending`, `set_repeat_*` and `repeat::compact` are gone. Older project files load: the extra fields are ignored and copies stay copies.
- `GridEvent` is no longer `Copy`; its `apply` takes `Answers`. New errors: `CopyOntoSource`, `SignatureMismatch`, `HasCopies`, `InvalidCopy`.
- Export derives repeats and endings from the copies and no longer warns about measures written out.

## 2027-01-02: ties and legato over copy barlines
- `Measure::joins` is new. A note no longer rings into (or out of) a copy: `expand` clips it there unless a join links it to the next note (tie or legato).
- `.gp` import cuts notes at the barlines of repeated bars and keeps what crosses into a copy as joins; export folds bars that differ only by same-pitch legato marks.
- New `joins` module, `Expanded::flat`, `Project::write_back`, `EditError::CrossBoundary`. Deleting notes drops the joins they leave behind.
- Guitar Pro reads an unmarked bar after an ending as part of it: export names every pass on a shared bar there, `.gp`/`.gp5` import reads the rule.
- `ExportOptions::{min_repeat_bars, max_endings}` are new (defaults 1 and 8; `max_endings` is the highest pass an ending may name, 1 = no endings); a one-bar repeat played twice is now written as a repeat.
