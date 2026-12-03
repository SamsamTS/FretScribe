# Prompt 24 export: progress (delete at the end)

Branch: `feat/24-export` from `main` (`feat/21-tabs` was merged as #33 and no longer exists on the remote).

## Done
- Branch + this file; spike; parts A+B (crate `export`, Score, MusicXML; tests in `dev/tests/tests/export.rs`; XSD check passes with local copy: `MUSICXML_XSD=<musicxml.xsd> cargo test --release -p fretscribe-tests --test export -- --ignored`, needs imports in the xsd pointed at local xml.xsd/xlink.xsd).

## Next
- Part D (form in app, icons, Settings), README losses, CONTRACT_CHANGES, delete this file.

## Part C done
- `export_gp5` via `guitarpro` 0.6 (`Song::write((5,1,0))`), tests in `dev/tests/tests/export.rs` (round trip, tempo mix-table, empty/unplaced). GP string numbers count from the highest string; frets = fret - capo; bend point value = 2 x semitones; tempo change = beat mix table tempo.

## Decisions
- Bend chain A->B->C is ONE sounding note: B/C events become ties of A's pitch; offsets in `Fx.bend`; MusicXML `<bend>` per step (down = `<release/>`, negative alter).
- `MusicXmlOptions.tab_staff` (default off: two staves may double playback in MuseScore). No `Gp5Options` (nothing useful to choose). Pitches written sounding; fret absolute (GP5: fret - capo).
- Tests need ALSA only because `fretscribe-tests` depends on the app.

## Spike (GP5)
- `guitarpro` is 0.6.0 (edition 2024; deps encoding_rs, fraction, quick-xml, zip, serde, thiserror). `Song::write((5,1,0), None)` writes a GP5, `Song::read_gp5` re-reads it: title, artist, tempo, tuning, capo (`track.offset`), fret count, time signatures, slide, palm mute and tuplets round-trip. Decision: use the crate (no hand-written writer). Not verified in Guitar Pro/TuxGuitar here.
- Per-measure tempo is not read from `MeasureHeader.tempo` in GP5: write it as a beat `mix_table_change.tempo` on the measure's first beat (check in part C).

## Audit (differences from the prompt text)
- `project.notes` is THE guitar transcription (no per-track notes); audio tracks are never exported.
- `staff::layout(&[Note], &[Measure], &StaffOptions{key, beat_rule, guitar_octave})`; 8vb/strict live in `UiState.guitar_8vb` / `UiState.strict_beats` (session.rs:416 builds the options). Layout has no string/fret: look up by `StaffNote.id` in `project.notes`.
- Layout: `StaffEvent {measure, beat_pos, duration, rest, notes, graces, ...}`, `tuplets` (event indices), `links` (HammerOn/PullOff/Slide/Bend + label), 24 ticks per quarter in the layout vs 48 in `core`.
- Techniques in model: Slide, Bend, Harmonic, PalmMute, Tie, Dead, PinchHarmonic; `vibrato` is a separate bool field (prompt 23 merged); `legato: Option<LegatoLink{kind, from}>` on the destination; `grace_of: Option<GraceNote{main, kind}>`; `Measure::let_ring`.
- No title/artist field in `Project`; track names exist (`Track::name`), no project name in the model.
- Export toolbar button is a disabled stub (toolbar.rs:177); `Request` has only AddTrack/Save/SaveAs.
- Icons `export-musicxml.svg` and `export-gp.svg` are NOT in `crates/ui/assets/icons` (only in the project docs `icons/`): copy them and add them to the `kit` list in part D.
- Project name: `Session::name()`; no title/artist model fields.
- No pre-bend exists in the model (a bend is `Technique::Bend` + `link_to`; bend and release is a chain A->B->C); a pre-bend cannot be produced, so none is exported or tested.
- Pitches in MusicXML are the sounding pitch (`spell(midi, key)`), 8vb only changes the clef octave change.
- Dialog pattern: `theme::dialog(ctx, title)` windows in `editor::dialogs`; `dialog_open()` gates tab switching; toasts via `Session::toast`; `Job::spawn` for workers; `core::write_atomic`; `Settings` is serde with `read_over` tolerant reads.
