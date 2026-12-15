# Prompt 32 progress (delete when done)

Spec: project doc `claude/32-measure-editing.md`. Branch from `main` (7ecdcd2).
Build: `cargo test --profile fast-test --workspace`; alsa installed via apt `libasound2-dev pkg-config`.

## Steps
- [x] A audit
- [x] B data and analysis
- [x] C project creation
- [x] D Edit measures mode
- [x] E chord and key lane
- [x] G (added by the author) free-text chords: any text is kept and shown, unknown ones in italic with a tooltip; display only
- [ ] H (added by the author) optional chord names above the staff in Guitar Pro export and import
- [ ] F remaining tests, CONTRACT_CHANGES, CONVENTIONS, manual checklist

## Audit: where the code differs from the prompt
Grid cover
- `measures::cover_audio` / `Project::cover_audio` (called by `Session::push`, merged into the edit) only handle the end; `Project::new` starts at 0.
- Head padding: prepend while first start > 0 (tempo/sig of the first), drop unused leading measures ending <= 0.
  Cover up to 0, not to a track offset: nothing before 0 is audible (`seek` clamps).
- After prepending, normalise note positions: a negative tick on the old first measure would not mark the pad as used.
- Drag/delete/insert need no extra rule: the same cover runs after each.

First measure before 0
- No validation forbids it; TempoMap, save, notation, export use relative beats. Nav `scroll_limits` fine.
- `ui/grid/header.rs` "selected": the region clamps to 0, so compare with `m.start_sec.max(0.0)`.
- Overview and region already clamp. Exports include the padding measure as a leading (rest) bar, numbering counts it.
- `import::place(Replace)` starts at measure 0, i.e. the padding one: needs a first-measure index (form import).

New `Project` field (`harmony`)
- core: `Snapshot`/`Delta` (capture, restore, diff, compose, expects, apply), `notes_scratch`, `Project::new`,
  lenient + skip-if-default serde, `format_shape.txt` + `format.rs` test. Old files open unchanged.

Paths that edit measures
- `GridOverlay`: barline drag, barline context menu (structure + auto-fit), header tempo/sig popups,
  auto-fit/lock/let-ring toggles, overflow menu. (Number = select/loop only.)
- Toolbar Grid group: auto-fit button, auto-tempo menu (`set_tempo_scoped(0, ..)`).
- Keyboard: only let ring (`I`, note editor); stays allowed. New toggle goes in `ui/note_editor/keymap.rs` (Esc reserved).
- `editor::handle_grid`, `confirm_delete`, `Session::{toggle_auto_fit,start_auto_fit,apply_auto_fit}`.
- Automatic, unchanged: cover_audio, undo/redo. Import (`import_form`) changes measures on explicit request: keeps working outside the mode.

Tempo mapping
- `tempo_bpm` is quarter BPM: `sig.beats() * 60 / downbeat_interval`. Tracked beats per bar = `numerator / beat_group()`
  (`bars::beats_per_bar`), so in 6/8 `TempoHint` and `tempo_curve` are dotted quarters (= tempo_bpm / 1.5).
- Last downbeat has no successor: take the previous bar's duration.

## Design decisions
- `Chord`, `Quality`, `Key`, `chord_label`/`key_label` + parsers in `core::harmony`; `analysis` re-exports.
- Shared tonal step `(spectrogram, beat times, bar indices, window) -> Vec<BeatHarmony>` = `tonal::analyse` + `key_bars`.
- Drag: new core op (both neighbours refit, others stay); Ctrl+drag shifts following until a locked measure,
  the one before it refits. `move_measure_start` (today: following un-anchored shift) is replaced by these.

Deviations so far: points all go to `HarmonyOptions::barlines` (`first_downbeat` unused); "Barline at playhead" adds a
point only, "Analyse" applies it.
