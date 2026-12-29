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
- `ProjectEdit` is a delta. Undoable: notes, measures, tracks, `source_track`, tuning, capo, `reference_hz`; only changes to these mark a project unsaved. The live track fields (`volume`, `muted`, `solo`, `spectrogram_collapsed`, and the audio paths) are never restored, so **the app re-sends track state to the player after every undo/redo**; all but the paths stay out of the project file.
- Every other change to those undoable values must be inside the undo step it follows (as `Session::push_note_edit` does with tab inference), or the history diverges and is cleared. On open the app only gives tabs to notes without one.
- A diverged history is cleared (`UndoStack::undo/redo` return `None`; `take_diverged` lets the app say so). `UndoPolicy` thins old entries. `ProjectFile::history` is optional (autosave carries it) and discarded by a lossy load; `from_saved` never fails, it keeps the newest run that replays.
- `UiState` is per-project state outside the project file (the app's `state/<project_id>.json`): view, listening and mixer. Not undoable. `fit_to` makes a stale or copied one match the project; `apply_mix` / `capture_mix` move the live track fields. An unknown `synth_preset` is kept and plays as the default. `LEVELS_MIN_GAP`, `GAMMA_RANGE`, `Q_RANGE` live here. `read_over` reads it, and the settings, field by field over a base value.
- Project format rules (omitted defaults, `revision` / `version`, lenient reading): CONVENTIONS.md. When `ProjectFile::lossy` is set, the original must not be overwritten.
- `Track::audio_rel_path` (relative to the project file) is tried before `audio_path`.
- `perform::performance` defines what is played, in project time without the reference pitch; anything else that needs the sound (a MIDI export would) consumes it with `auto_vibrato = false`. The MusicXML and GP5 exports do not: they write the notation, so they read the staff layout.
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
- `beatfit`, `sync`, `pitchref` and `notes` are not re-exported at the root. `envelope_input` is `None` unless the track is used for beats. Auto-fit callers pass the toolbar's note policy (2026-12-06).
- `sync::estimate_offset` wants both signals at one rate (`project_time = audio_time + offset_sec`) and takes about 300 MB for two 3-minute tracks. `pitchref` only estimates: cents from the 440 grid in -50..=50, so a capo or semitone shift reads about 0.

## notation
- Tab: `assign_tabs*` take `&NoteTimes`; indices refer to the passed slice. The app calls `assign_tabs_ranges` after a note edit (`Effect::Edit::affected`) and `assign_tabs` on tuning or capo changes (on open, only to fill missing tabs). Locked notes are never rewritten. Slide, bend and legato chains share one string. Open strings cost 0.75 of the fret distance. Stored frets are absolute (the capo shifts the open pitch). String labels: the top string is lowercase.
- Staff: `staff::layout` is pure, rerun after any edit. `StaffNote::step` is the WRITTEN pitch (0 = bottom line E4, guitar octave applied). 24 ticks per quarter; each quarter picks its best grid division (straight wins ties); rests are derived and never cross a main beat; grace notes take no time (brush stroke notes are not graces: the staff sees them as the plain chord at `chord_onset`, `StaffEvent::arpeggio` carries the sign).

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
- `note_editor`: `NoteEditor::handle(env, input) -> effects` is pure (`collect` builds the input from egui). `Effect::Edit { edit, merge, affected }` goes on the undo stack with the re-tab of `affected` folded in; `Effect::SnapGrid` is stored by the app. While `in_mode()` (grace entry), keys go to the editor. Clipboard and let ring actions are handled by the editor (`action::apply` ignores the clipboard ones).
- `Keymap`: one default table, overridable by `keymap.json` (the app picks the path and shows load errors); Esc, clipboard events and undo/redo are fixed.
- `tab_view`: the app owns `TabViewState`, applies edits with `tab_view::apply` / `apply_tuning` (one `ProjectEdit` each) and shows the view before the note editor collects keys (it consumes Up/Down/Tab while the pointer is over it). `tab_view::panel_height` animates the sheet & tab panel down to `TOOLBAR_HEIGHT`; `notation_tools` is its header-column panel and edits the `TabPrefs` it is given. `TrackLanes` takes `LaneOptions` by value and returns them in its output. Neither widget state keeps preferences.
- Click to seek: widgets report `SeekRequested`, and the app also seeks on unclaimed timeline clicks. A click on a note never seeks.
- `GridOverlay::with_header` draws the measure header; its editing events carry the notes policy (Alt inverts it).
- Fonts and icons: `kit::install` (SVG loaders), `theme::install_fonts` and `staff_view::install_fonts` (bundled Bravura, with its licence) at start-up.
- `tabs::TabList<T>` holds the tab rules. `close` keeps the last tab and returns `Close::Last` (the host closes the app); `others` / `right_of` only list tabs, so the host can ask about each one.
- `title_bar::show` goes before any other panel, in a window built with `title_bar::decorate` (needs `kit::install`): tabs in, `TabEvent`s out, the host owns the list. It takes Ctrl+N/W, Ctrl+(Shift+)Tab and F11 itself and sends the window commands, including the title (`<tab> - <app>`) and `Close` (intercept `close_requested` to veto). `dev/demos/examples/wintab_demo.rs` is a throwaway host.
- `toolbar_layout` is pure: where the toolbar groups go for a window width, given each group's width.

## app
- Library `fretscribe_app` plus the `fretscribe` binary; projects are `.fretscribe`.
- `Settings` is the only live copy of the app-wide preferences (`SharedSettings`; `Session::prefs` / `prefs_mut`). Nobody saves it: like `Session::due_state`, the shell's throttle writes whatever changed.
- Every write or removal of an autosave, state or settings file goes through the one `writer::Writer`; call `sync` before reading one of them back.
- The performance is cached and debounced (`Session::poll_performance`, `PERFORMANCE_DEBOUNCE`) and `player_sync::full_sync` takes it; the synth mix is 0 while the synth is off, the volume is kept.
- Spectrograms are recomputed in the background when Q changes (`Session::q_changed`). Beat-fit results (`fits::FitStore`) last for the session only.
- The built-in colour maps are always listed; a changed disk copy shows as `<name> (Custom)`.

### 2026-11-30 audio: dependency update (symphonia 0.6, rodio 0.23, rubato 5)
No public API changed. Decoded audio keeps its start alignment. Behaviour differences:
- `decode_file`: an AIFF with a chunk after the audio no longer gains one noise frame; very short Ogg Vorbis streams lose their end padding.
- `read_tags`: AIFF and ID3v1-only (also APE) tags are now read, ranked after ID3v2 and native tags; WAV values lose their trailing NUL.
- Output: stream errors go to `log` (occurrences 1, 2, 4, 8...). cpal 0.18 opens Windows' virtual default device, and its handling of a device switch or unplug differs.

### 2026-12-01 save format: project / state / settings split
The old project format is not read (no migration; `version` stays 1, `revision` 0). Folded into the sections above.
- core: `UiState` left `ProjectFile` and gained speed, synth on/volume, reference track, per-track mix and `ever_saved`; app-wide fields (auto vibrato, colour map, gamma, lane and tab options, overview snap) moved to `Settings`. `ProjectFile` gained `revision` and `lossy`. New: `CURRENT_REVISION`, `read_over`, `clamp_levels`, `TrackMix`.
- ui: `ToolbarState` no longer reads its lists leniently itself.
- app: `AutosaveWorker` became `writer::Writer`; `Settings::load` also reports a file that is not a JSON object, and `Settings::save` is gone. Saving a saved project to another file gives it a new id.

### 2026-12-01 undo history: no changes outside it
Folded into the sections above. core: the audio paths became live track fields. app: `Session::infer_affected` became `push_note_edit`, `infer_all` became `infer_missing`.

### 2026-12-02 tabs and a single instance
- ui: the note keymap defaults `select_next_extend` / `select_previous_extend` moved to Ctrl+Shift+Right / Left (Ctrl+Tab / Ctrl+Shift+Tab switch tabs and win over the user keymap). `kit::uid` / `kit::set_scope` replace `Id::unique` outside the title bar: widget ids are per tab. `TabList` gained `get`, `ids`, `iter_mut`, `TabId::raw`. `note_editor`: `Effect::CopyText`, `Effect::RequestPaste`, `Input::PasteText`; the clipboard is the system's (JSON with `format` + `version`, rejected whole if anything is unrecognised); `Clipboard::to_text` / `from_text`, `paste_notes` and `ghost` take the destination tuning and capo; `action_buttons` / `header_tools` lost their clipboard flag (Paste is always on). Home and Open icons removed.
- core: `strict_from_json` (from the crate-private `wire`).
- app: `App` holds a `TabList<Screen>`; `Request::Home` and `Request::Open` are gone (Ctrl+O everywhere, New tab = home page). Recovery copies are per tab (`autosave_path(dir, id, copy)`) with a `.origin` note beside them (`original_of`), no longer looked up in the recents. New `tabs` (open rules) and `instance` (lock + Unix socket / Windows named mutex and pipe; `App::new` takes the `Server`).

### 2026-12-03 export: MusicXML and Guitar Pro 5
- New crate `export` (depends on `core`, `notation` and the `guitarpro` crate for GP5): one private `Score` built from the project and `staff::layout` (no re-quantising), written by `export_musicxml` and `export_gp5`; `known_losses` lists what is known without building. `ExportOptions` (title, artist, `guitar_8vb`, `strict_beats`, `MusicXmlOptions`) is serde with defaults. A bend chain (A -> B -> C by `Technique::Bend` links) is one sounding note; a chain whose first step goes down is a pre-bend (written as the pitch it releases to). `ExportOptions` also has `tempo_tolerance_pct` (consecutive bars within it share their rounded average tempo) and `trim_trailing` (skip empty measures after the last note); a bend is written with points following the time of its whole chain (Guitar Pro spreads it over the tied notes); files carry a "Made with FretScribe" credit (`HOMEPAGE`); MusicXML tab strings are numbered from the highest string; Guitar Pro 5 has no double dots, so those values are written as tied pieces; several graces on one note become regular notes of their editor length (on the beat from the main note, before it from the previous event), keeping their link kind. The 8vb and strict-beat choices are parameters of the export, never read from the view.
- app: `Request::ExportForm` / `Request::Export`; `Session::export` holds the tab's form (`export_form`); `Settings` gained `export_format` and `export_musicxml`. The toolbar's Export button is live. ui: icons `export-musicxml`, `export-gp` added.
- Corrected: the performance is for sound only (see `perform::performance` above); MIDI, ASCII tab and PDF/SVG exports were dropped.

### 2026-12-05 import: MusicXML and Guitar Pro 3-5
- New crate `import` (depends on `core`, `notation`, `guitarpro`, `roxmltree`, `zip`): both readers fill one private `Score`, built once into a `Project` without audio. `import`, `inspect`, `place` (Replace / Append into an open project), `first_free`; `ImportOptions` has `track`, `tempo`, `bars`, `onto` (signatures of the target measures) and `tuning` (place the notes on a project's tuning).
- notation: the tables the export owned are shared: `Base::value/name/from_value/from_name`, `Duration::file_ticks`, `tab::file_string`, `tab::node_semitones`, `tab::BEND_POSITIONS`. core: `recompute_starts` is public.
- A bend chain imported is written on one fret, its lowest note's (what `assign_tabs` does).
- app: `Settings.import_dir`; `Session::import` (the dialog of an open project, `import_form`); `Request::ImportPick`; `FormState::import` and `Validated::notation` carry the notes of the new-project form; `FormAction::Create` is boxed and `PickMain` added. The toolbar's Import button is live. A track with no audio path at all is not "missing audio" (`paths::has_audio`).
- export: a grace note's link to its main note (hammer-on, pull-off, slide) is written (GP5 grace transition, MusicXML notations) and read back; links starting at the end of a bend chain are written; GP5 bend positions are rounded, not truncated (a chain no longer shrinks at each round trip).

### 2026-12-06 prompt 26: auto-fit follows the note policy
- Auto-fit (toolbar button, header toggle and its Ctrl propagation) uses `UiState::note_policy`: follow = `FollowGrid`, stay = `KeepAudioPosition`. Before, the toolbar path hard-coded `KeepAudioPosition`. Alt no longer inverts it for the header toggle (grid drags only). `Session` is the one place choosing it: `GridEvent::AutoFitToggled` and `FitRequest::Toggle` lost their `policy`.

### 2026-12-06 prompt 26: Alt hides the notes
- Alt no longer disables snapping: `Mods.alt` is gone and `EditCtx.alt` became `no_snap` (plans that must not snap: the nudge commands). Region edges (overview and lanes) snap with the overview's snap toggle, Alt inverting it as before. The offset drag keeps Alt (no sync snapping), grid drags keep Alt (inverts the note policy).
- While Alt is held and `NoteEditor::alt_hides()` (idle or drawing; Move, resize, marquee, links, pastes... ignore Alt once started): `TrackLanes::notes_hidden` hides the notes, ring tails, ghost and collapsed-lane ticks; `note_editor::collect` makes no press, hover, command, paste or exact-edit input (Escape and the events of a draw go on); the row buttons are disabled; `spectro::pointer` starts no draw for a press made with Alt (a click still seeks).
- A right-drag on the source spectrogram with Alt held at the press creates, moves or clears the region like on the other lanes.
- Lane waveforms draw the region's two edge handles and drag them with the left button (`tracks::region::handles`, 8 px zones, above the offset drag). A draw starts after 8 px and 120 ms (`spectro::pointer::DRAW_START_PX/SEC`).

### 2026-12-06 prompt 26: linked note to grace note
- `NoteAction::ToGrace` (Ctrl+G, row button `to-grace`, shown when a link exists) and `NoteAction::FlipGraceTiming` (Shift+G, key only); each is one `NoteEdit` and reports the notes to re-tab in `Applied::affected`. Core: `Project::note_to_grace(id) -> Result<LinkChange, GraceError>` (N keeps its start and end, becomes an `Acciaccatura`, the main note starts at N's end; the link keeps its type when valid, else legato, else is removed; refused for a note with an incoming link, grace notes of its own, a dead or harmonic technique, a grace main, or longer than its main) and `Project::flip_grace_timing(id)` (main start := grace end for `Acciaccatura`, := grace start for `Appoggiatura`; the grace note never moves). `GraceError` gained the matching variants.
- Playback: an `Appoggiatura` is no longer played just before its main note: it sounds where it is written and its main note starts at the end of its latest on-the-beat grace note (`perform::performance`, chain heads only). An `Acciaccatura` still ends where its main note starts.

- Seeks made on the tracks (lane clicks, empty-area clicks, the note editor's seek) go through `Session::seek_snapped`: while the overview's snap toggle is on they snap to the snap grid division, or to the beat when none is selected; holding Alt inverts it (`Session::alt_held`, set each frame).
- `NoteAction::ToGrace` is reversible: on a grace note it turns it back into a regular note (`Project::grace_to_note`; on the beat it eats the start of its main note). Playback: the delayed start of a main note after an on-the-beat grace note is applied to its span, so a slide or legato from that grace note happens where the grace note ends, as for a grace note before the beat.

### 2026-12-06 - note editor toolbar regrouped
- `action_buttons` returns 17 buttons (prompt 33 added Ghost, Slide, Slap and Bend) in the groups `note_editor::GROUPS` = [4, 9, 4] = editing (Copy, Cut, Paste, Delete), techniques (Link/Unlink/Type, Bridge, H/P, Slide, Slap, Bend, Dead, P.M., Harm), effects (Brush, Grace/To grace/Swap, Vib, Ghost); the header draws them as separated groups. Link shows Link with no link in the selection, Unlink with 2+ selected linked notes, else Type; Grace shows Swap when a grace note is selected, To grace when the selection has a link, else Grace. The Brush button runs `NoteAction::CycleBrush` (prompt 27). The Let ring button is gone (key I stays).

### 2026-12-06 - GP5 bends per beat; staff bends stop at the destination
- GP5 export: every beat of a bend chain carries a graph of its own (Guitar Pro 7 reads them per beat; a head graph spread over the ties gave the ties bends of their own). A note with a bend link bends over its whole length into the next note's level (`(0,a),(12,c)`) and the next note holds (`(0,c),(12,c)`); none at level 0. Levels between the beats of a long bend are odd quarter tones so the import tells them from a new note's. The import reads each piece's first and last level (`Piece::bend_ends`, `Merged::feed`); MusicXML keeps chain-relative positions.
- Staff: a bend arrow ends at the start of the destination note (it used to run to its end).

### 2026-12-07 - a bend that continues a bend is one chain
- A bend source that starts where a bend ended (contiguous, same pitch, no outgoing link on the earlier note) goes on with the same note: tab inference puts the whole chain on one string and fret (the lowest pitch's), the GP5 export writes it as ties of one sounding note, and the GP import splits a hold followed by a bending piece into a new note of the same pitch (no link between them).

### 2026-12-07 - synth solo
- `UiState::synth_solo` (saved, default off): only the synth is heard, every track is muted (`player_sync::full_sync`), the synth is forced on (`Session::set_synth_solo`), no lane is audible. It is exclusive with the tracks' solos: switching it on releases them, soloing a track releases it. Listening group: a solo button beside the synth toggle; collapsed, a solo icon after the last separator of the chip, toggled by a right-click on it.

### 2026-12-07 - bend chains follow explicit ties only

A bend chain goes on only through an explicit Tie link (destination -> next bend source); two contiguous same-pitch bends without a link are separate notes again (no tie in the GP5 export, no shared fret in `assign_tabs`). A Tie target that is a bend source no longer counts as a hammer/slide arrival, which left the whole chain unplaced ("?"). The GP5 import writes a Tie link where a chain goes on at the same pitch (it used to leave the notes unlinked).

### 2026-12-08 prompt 27: brush strokes
- Model: `GraceKind::{StrokeDown, StrokeUp}` and `GraceNote::on_beat` (stroke kinds only; serde default, omitted when false). A stroke is a chord `n1..nk` in strum order (down ascending pitch, up descending): `nk` is the main note, the others carry `grace_of { main: nk, kind, on_beat }`, no links. Stored times are the sounding times; ends are unchanged. `Note::grace()` is the real grace data (strokes excluded), `Note::stroke()` the stroke data; every grace consumer (`grace.rs`, `perform`, `ring`, links, overlap, `with_grace_notes`, tab solver `apart`, UI) uses `grace()`, so strokes play, ring and are placed on strings as ordinary notes. A reader without the kinds drops the stroke notes (prompt 23 rule); `CURRENT_REVISION` stays 0 until the first release, the format snapshot was updated.
- `core::stroke`: `stroke_selection(ids, dir)` (new stroke down on the beat, or flip the direction of strokes among `ids`; `D` = `STROKE_TICKS` capped by `MIN_STROKE_NOTE_TICKS`), `flip_stroke_timing`, `unstroke`, `stroke_group`, `chord_onset` (= `on_beat ? n1.start : nk.start`), `stroke_info` and `collapse_strokes` (the notation's view: the plain chord at its onset). `StrokeError` lists the refusals. `LinkError::Stroke`: stroke notes take no links (the main may). Deleting never cascades: `repair_strokes` (run by `remove_note_set`) promotes the last-playing note to main and dissolves a one-note stroke.
- Notation: `staff::layout` collapses strokes first and sets `StaffEvent::arpeggio`; rests and rhythm equal the plain chord's. Spectrogram: `LinkKind::Stroke` glyph (vertical arrow from `n1` to `nk`, `HitZone::Arrow` of `n1`, right click unstrokes), stroke notes are blocked for link points. Staff and tab draw a straight brush arrow (`staff_view::brush_arrow`, head where the strum ends: top for `StrokeDown`) beside the chord, not an arpeggio sign; the tab draws the chord at its onset.
- Input: `NoteAction::CycleBrush` (D since prompt 33, B is Bend) and `FlipStrokeTiming` (Shift+D); `UnlinkSelection` no longer unstrokes (prompt 33); copy takes a whole stroke when any of its notes is selected.
- Export: MusicXML `<arpeggiate direction="down|up"/>` on every note of the chord, written at `chord_onset`; GP5 beat stroke with the speed nearest to the step between notes. Import: MusicXML `arpeggiate` and GP5 beat strokes build a stroke on the beat (default length); GP5 reports speed/timing as lost, and export reports before-the-beat strokes.
- Follow-up: dead notes can be brushed (harmonics cannot). The note editor draws stroke notes with a common start (all but the last span from the first start to the last note's start, so their width is the stroke's duration; the last starts with them on the beat, else where they end). Staff and tab see one chord: common start (chord onset) and common end (the last note's); playback keeps the stored times (`spectro::glyphs::stroke_shapes`, display only).
- Follow-up 2: making a stroke sets every end to the longest note's end and `D` = the shortest note's length (capped by the default 16th and so the last note keeps a minimum length). The editor shows all notes but the last with the stroke's duration; `Project::resize_stroke` (end-drag) changes `D` for them, or the common end for the last note; start edges of stroke notes cannot be dragged. `order_strings` re-deals the chord's strings by pitch when a stroke is made or reversed (unlocked notes, frets playable); the tab solver does not enforce it afterwards.
- Follow-up 3: tab solver adds a stroke cost (strings adjacent, pitch order, no crossing; locked notes still win); moving any stroke note moves the whole stroke and the drag ghost shows the aligned chord; spectrogram dashes only the non-main stroke notes (the last played note is plain, dead or not).

### 2026-12-11 prompt 30: popup theme
- `ui::popups` (re-exported by `kit`) replaces `theme::dialog`, `theme::modal`, `kit::popup`'s own frame, `kit::menu_rows` and `kit::enter_escape`; `kit::is_open(ui, &str)` is now `kit::field_open`, `kit::is_open(ctx, Id)` reads the popup stack. `kit::install` registers the stack's begin-pass hook; `theme::apply` re-applies itself when the scale changes.
- `kit::text_field` consumes the Enter/Escape it uses. `Toast` has a `kind` (`Toast::of`, `Session::toast_kind`).
- Session: analysis results are cached with their inputs (`Session::analyses`, `request_tempo`, `request_pitch`; `start_sync` reuses known candidates); `sync_open` asks the track's offset popup to open, `exact_at` places the exact edit. `TrackLanes::sync` (`SyncView`) carries the alignment state to the offset popups.

### 2026-12-12 prompt 31: harmony analysis
- `analysis::harmony`: `analyse_harmony` (tracked beats, per-beat chord and key with confidence, downbeats, meter candidates, a chord-change envelope for `combine_envelopes`), `chord_label`, `key_label`. Nothing in the app uses it yet.
- `beatfit::onset_envelope_band(mono, sample_rate, band_hz)`; `onset_envelope` is the 60..5000 Hz case, unchanged.
- Differences from the prompt: `bpm_range` is `Option` (now part of `TempoHint`); the reference pitch offsets the spectrogram grid (`min_midi`) instead of shifting rows; `alternative_bpm` added.
- Once the meter is known, beats and downbeats are found again as whole bars (`harmony/barline.rs`), so setting the meter changes the beats, not only the bar phase. `HarmonyOptions::first_downbeat` and `barlines` hold the measure starts the user knows.
- Reported keys come from the confident chords and change at barlines only.
- The prompt's `bpm_hint` and `bpm_range` are one field, `HarmonyOptions::tempo` (`TempoHint::{Auto, Steady, Range}`, parsed from "120" or "55-72"), so they cannot be combined.

### 2026-12-15 prompt 32: measure analysis, Edit measures mode, chord and key lane
- `core::harmony`: `Chord`, `Quality`, `Key`, labels and parsers (re-exported by `analysis`). `Project::harmony` holds only what the user entered: `pins` (barlines), `chord_edits` (any text), `key_edits`, in source-track audio time. Analysed values are never saved.
- `measures_from_downbeats`; `cover_audio` pads both ends; `Project::{move_measure_start(index, sec, ripple, policy), replace_measures}`; `GridEvent::MeasureMoved::ripple`; `drag_limits(.., ripple)`.
- `analysis::harmony::analyse_chords` (chords and keys on known beats), `TEMPO_PLACEHOLDER`, `TEMPO_TIP`.
- New projects take their measures from `analyse_harmony` (tempo field: auto, one BPM or a range; time signature may be Auto). Measures change only in "Edit measures" (toolbar, M). Chords and keys are recomputed by the session when the beats, source track or reference pitch change.
- `ui::tracks::{LaneHarmony, Unit, blocks, label_left}`, `TrackLanes::harmony`, `TrackEvent::HarmonyEdit`; the source lane is one strip taller.
- Guitar Pro 5: chord names, `ImportOptions::chords` (default on), `ExportOptions::{chords, chord_names}` (default off).
- `Project::ignored_head`: a leading measure that audio covers for no more than a beat and that holds no note is not a measure: no number in the header, skipped by import and by GP/MusicXML export. It is still stored in the file (the undo history holds whole grids). `HeaderData::ignored`.
- After project creation the form's tempo and time signature are copied to the Note & grid toolbar (`form::tempo_text`).
- Auto-fit is removed (`Measure::auto_fit`, `set_auto_fit`, the header toggle, the toolbar button, the fit menu entries): "Analyse" aligns the barlines to the onsets, and so does project creation. Old files keep loading (the field is ignored).
- `Project::analyse_tempo` / `analyse_sig` hold the toolbar's analysis fields (not undoable, saved); creation fills them from the form.
- Analysis grids: barlines stay where measured, the stored tempo of each measure is the song's steady tempo (when within 5%) or its run's rounded median, and measures that no longer start where the previous tempo says are `anchored`. The header shows the tempo the barlines really give, greyed, beside the defined one (`TempoMap::effective_bpm`): `94 (92.6)`. `FitStore`/`FitInfo` and the header's anchor pin are gone.

### 2026-12-17 prompt 28: repeats and alternate endings
- `Measure::{repeat_start, repeat_end, repeat_of, repeat_pass}` (serde default, omitted when default; revision unchanged). `repeat_pass` is stored as well because the passes cannot be told from `repeat_of` alone. A copy holds no notes; the first occurrence is always the real measure; markers sit on the first and last real measure of a section.
- `core::repeat`: `sections`, `passes`, `pass_label`, `display_number`, `Project::{set_repeat_start, set_repeat_end, set_pass, add_ending, remove_ending, display_number, to_source}`, `expand` (derived project with copies written out), `fold` (pointer time in a copy to its source), `compact` (marks for a score without copies). `EditError::{RepeatConflict, CopyMeasure, InvalidRepeat}`; split and merge refuse copies, sources and marked measures. Measure numbers shown everywhere are display numbers (copies are not counted).
- `ui::repeats`, `GridEvent::{RepeatStartToggled, RepeatEndChanged, PassToggled, EndingAdded, EndingRemoved, MeasureRevealRequested}`; icons `repeat-start`, `repeat-end`, `alt-ending`. `Session::shown` (the expanded project the views and the playback read) and `Session::view_project()`.
- Export: `ExportOptions::expand_repeats`; `Bar::{repeat_open, repeat_close, ending}`. Import: repeat bars and endings become markers and copies (`Score::unroll`); `import::place` carries them. The old "Repeats are not expanded" lines no longer hold.

### 2026-12-19 prompt 102: UI performance
- `core::NoteTimes` derives `PartialEq`. `ui::kit::memo_shape` (crate-private) keeps a built shape in egui memory while its inputs are unchanged; used by the waveform meshes and the grid lines. `SpectroCache` keeps the `NoteScene` between frames (`scene_builds` counter) and the spectrogram texture is rendered 3 visible windows wide (`renders` counts only real re-renders; scrolling inside the margin reuses it).

### 2026-12-20 Guitar Pro export choice
- `fretscribe_export`: `Format::Gp5` is now `Format::GuitarPro` (the old name still loads from settings); `Format::extension(self, GpFormat)`; new `GpFormat { Gp5, Gp }` in `ExportOptions::gp_format`; new `export_gp` (Guitar Pro 7+ `.gp`) next to `export_gp5`, and `export_guitar_pro` which follows `gp_format` (default `Gp`). Settings gain `export_gp_format`.
- `fretscribe_export`: `.gp` is now written by `gpif.rs` (zip of GPIF XML laid out like Guitar Pro's own); the `guitarpro` crate's `write_gp` is no longer used. `zip` is a workspace dependency.
- `.gp` details confirmed from a file saved by Guitar Pro: a brush stroke is a beat `Brush` property plus two XProperties (speed = 1920 / note value, start-on-beat flag), graces are beats tagged `BeforeBeat` or `OnBeat` (32nd), a tied note carries the palm mute of its origin.
- Export: several grace notes of one note stay graces in MusicXML and `.gp` (Guitar Pro 7 allows them); only GP5, with one grace per note, still turns them into regular notes (`score::build(.., keep_graces)`).
- Export: a grace note keeps the length it has in the editor (`Grace::dur`, from `score::grace_durs`) in MusicXML, `.gp` and GP5 (the GP5 grace byte counts 64ths); it was a fixed 16th or 32nd.
- `.gp`: a grace note inside a triplet is written as a triplet too (`PrimaryTuplet`); with a plain rhythm between triplet beats Guitar Pro added the bar up to a few ticks over its length (4.021 of 4.0).
- `.gp` details confirmed from a Guitar Pro 7 file: a bend is the note property `Bended` (not `BendEnabled`) with origin/middle/destination value and offset; a FretScribe slide is a legato slide (`Slide` flags 2; GP5 `LegatoSlideTo`).

## Prompt 33 (2026-12-21): ghost notes, pre-bend, shift slide, tap/slap/pop
- `Note::ghost: bool` (serde default, skipped when false; the format revision stays 0 until the first release): drawn in parentheses (staff Bravura parentheses, tab `(7)`, spectrogram dashed outline and "( )" tag), played at `PerformTuning::ghost_velocity` (50, capped under the other velocities). An older reader ignores the key and shows a plain note.
- `NoteAction::ToggleGhost` (key O, Ghost button, effects group): `action::toggle_flag` (shared with vibrato) sets or clears the flag on every selected note in one `NoteEdit`. `GROUPS` = [4, 6, 4].
- Export: MusicXML `<notehead parentheses="yes">`; GP5 note effect `ghost_note` (a ghost grace note is written plain: the grace effect has no flag); `.gp` writes `<AntiAccent>Normal</AntiAccent>` first in the `<Note>` (notes and graces, read from the user's Ghost_test.gp). The GP5 grace case says how many. Import: GP5 `ghost_note`, MusicXML `parentheses="yes"` (also on grace notes and on notes without string/fret).
- `GraceKind::PreBend` (core `Project::add_pre_bend`/`remove_pre_bend`/`can_pre_bend`; save format: new `grace_of.kind` value, older readers drop such a note): a one-tick grace at the main note's start holding the fretted pitch, no link, never played (`is_timed()` is false: no timing edits, a move changes only its pitch). The tab solver puts it and its main on one bend class. `NoteAction::Bend` (key B, Bend button; `cycle_bend`; second B while drawing places the pre-bend). Export reuses the bend chain: written pitch and placement are the pre-bend's, offsets raised by the gap (`fx.pre_bend`); import builds the new form for a first step above 0 at the note's start.
- `Technique::ShiftSlide` / `LinkType::ShiftSlide` (an older reader drops the technique and keeps a slide): cycle order slide (legato), shift slide, bend, legato, tied, dashed. `Slide` stays the legato slide. Playback: a shift slide ends its note and the destination is picked again (`perform` does not join them); drawing: legato slide = line + slur (staff, tab), shift slide = line only. `NoteAction::CycleSlide` (key S, Slide button: legato, shift, none; `Project::link_selection_as`). Export/import: GP5 `LegatoSlideTo`/`ShiftSlideTo`, `.gp` `Slide` flags 2/1, MusicXML `<slide>` (+ `<slur>` for legato).
- A dead note can be a slide's start or end, only as a mark: `check_link` accepts slide links with a dead note (never dead to dead: `LinkError::DeadToDead`), the dead note keeps `Technique::Dead` and stores the link as `link_to` alone (read as a legato slide); `unlink` and deleting the other end keep it dead. Playback does not join it with the real note. Export drops the dead note and gives the real note a slide in/out mark (direction by pitch); GP5, MusicXML and `.gp` write it (`.gp`: `Slide` flags 4 out down, 8 out up, 16 in from below, 32 in from above, added up on a note with both; confirmed from a Guitar Pro 7 file), import does not read it back.
- `Technique::{Tap, Slap, Pop}` (an older reader drops the note's technique): exclusive with the other techniques, eligible like palm mute (`Technique::is_slap`). One action and button `NoteAction::CycleSlap` (key T): tap, slap, pop, none from the first eligible note; the button label shows the state. Letters "T"/"S"/"P" above the note (staff, tab) and a tag in the spectrogram. Playback unchanged (plain note). Export: MusicXML `<tap/>` and `<other-technical>slap|pop</other-technical>`, GP5 beat slap effect (tapping, slapping, popping), `.gp` note property `Tapped` and beat properties `Slapped` / `Popped` (confirmed from a Guitar Pro 7 file); import reads all of them back.
- Key/button rule (prompt 33): the plain key or button adds or cycles and every cycle ends with off (Brush: down, up, none through `unstroke`; Slide, Bend, Slap, Harm likewise), Shift+key / Shift+click is the secondary action of the same feature: `ActionButton::shift_action` + `click_action(shift)` (Link/Type: `UnlinkSelection`, Brush: `FlipStrokeTiming`, Grace/To grace: `FlipGraceTiming`; the header tool row uses the same). Left as they were: L cycles link types without an off (Shift+L unlinks), G adds a grace each press (Ctrl+G reverses), Ctrl+I propagates let ring. Brush and links are independent per note: `check_link` and `stroke_selection` no longer refuse each other's notes (`LinkError::Stroke` and `StrokeError::Linked` are gone), link order is read from `collapse_strokes` times, unlink only unlinks and the off step is the only way to remove a stroke (right-click on the stroke arrow also removes it). Graces keep their stroke exclusions.

### 2026-12-23 - a bend and its landing note are one note on the staff and in the `.gp` file
- `staff::merge_bends` (`StaffOptions::merge_bends`, default on): a Bend link whose landing note does not bend on is merged into the bending note, which takes the landing note's end and link; `StaffLayout::bends` holds its span (semitones, where the move ends as a share of the merged length, label). The staff draws one note with a bend arrow; the tab keeps both notes (the landing one greyed, in parentheses, like the notes a bent note is tied on to).
- Ties that touch a bend or change the pitch are never merged into one sustained note (they are beats of their own).
- `.gp` export (merge on; GP5 and MusicXML keep separate notes): `BendDestinationOffset` is the bending note's length over both lengths, and every beat tied on within a bend chain carries a graph (a hold is origin = destination, offset 100). The importer reads a plain two-point bend without its middle step, and a last tied piece reaches its level where the graph ends.

### 2026-12-24 - dependency update (prompt 35)
- roxmltree 0.21 (import): some malformed XML that used to load is now rejected, and `Node::attribute` matches local names, namespaced ones included.

### 2026-12-29 - note editor redesign (prompt 36)
- `ui::spectro`: `SpectroOutput::notes: NoteLayer` must be painted by the host (the widget no longer paints notes, pitch labels or its playhead); `TrackLanesOutput::notes`, `LaneOutput::notes`.
- `NoteScene::hit(pos)` / `hit_test(geo, notes, times, pos)` lose the hovered note. `HitZone` keeps `Body`, `LeftEdge`, `RightEdge`; `link_points`, `LinkPoint`, `Side` are gone. `Glyph::Arc` is now `Link { kind: LinkKind::Legato }`, `arrow_tip` is `head`; new `LinkKind::{ShiftSlide, Legato, PreBend}`; new `spectro::Look`, `NoteScene::paint`.
- `note_editor::draw::retype`, `NoteEditor::draw_info`, `SpectrogramView::info`, `TrackLanes::info`; `paint_overlay(painter, geo, editor)`. `Readout::pitch` is the lane's note and frequency, without cents.
