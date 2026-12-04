# Import progress (delete at the end)

Branch `feat/25-import`, from `feat/24-export` (export is NOT merged into `main`; main stays untouched).

## Decisions (user, after the prompt)
- Import form options: tempo on/off (off: constant tempo), bars that do not add up (see below), tracks list with a preview.
- Tied notes are COMBINED into one note (no `Technique::Tie` links from import). Bend chains: tied tail merges into the head, then splits on the bend points.
- "Time signature" option read as: what to do with a file bar whose content differs from its declared signature:
  `Change` (the measure takes the signature its content has), `Overflow` (notes follow each other, bars ignored),
  `Truncate` (notes cut at the bar end, dropped if they start after it).

## Audit (differences from the prompt text)
- Note: `start`/`end` = `TimePos{measure id, tick}`, `TICKS_PER_BEAT` = 48, `string_fret` string 0 = lowest, absolute fret, `midi` = open + fret (capo inside the fret).
- Legato: on the END note (`legato.from`, no `link_to`); slide/bend: on the start note (`link_to` + technique); a linked note ends where its target starts.
- `Project::validate` requires >= 1 track. Audio-less project = one `Track` with `audio_path: None`. `Session::missing_audio` and the home `tile_status` count it as missing audio -> fix: a track with neither `audio_path` nor `audio_rel_path` has no audio, it is not missing.
- Measures: `Measure::new` is un-anchored; `start_sec` must be filled from the tempos (no public helper for a varying grid: computed in the builder).
- Settings has no last-folder field: add `import_dir`.
- Dialogs use `rfd::FileDialog` helpers in app.rs; drop handling = `App::dropped` (acts on the shown tab); Home has two fixed tiles (New Project, Open).
- No file/open menu exists besides Ctrl+O and the home tiles.
- MusicXML export writes `<pitch>` = sounding midi (no transpose), clef 8vb is display only; bends carry no time (GP5 does: points over the chain).
- Parsers: `roxmltree` (already in the lock via resvg) for MusicXML, `zip` 9.x (already via guitarpro) for `.mxl`. guitarpro 0.6 `Song::read_gp3/4/5`; `.gp/.gpx` out of scope (export dropped .gp because Guitar Pro refuses the crate's file).

## Done
- Parts A-C: crate `crates/import` (lib, score builder, GP reader, MusicXML reader), shared tables moved to notation, tests in `dev/tests/tests/import.rs` (round trips both formats, PyGuitarPro gp3/4/5 fixtures, bar modes, tempo off, fuzz).
- Spike: `guitarpro` 0.6 reads the export's gp5 and PyGuitarPro gp3/4/5 files (tempo changes, signatures, capo, ties, bend, slide, hammer, vibrato, palm mute (gp4+)). Kept. GP grace string is lost on read (limit).

## Next
- Part D (app): Settings.import_dir, no-audio not "missing", Home tile, form screen, drop, new tab, toasts.
- Golden MusicXML (transpose, parts, mxl), re-layout test, form tests + screenshot, real-reader validation, CONTRACT_CHANGES, README losses, delete this file.
