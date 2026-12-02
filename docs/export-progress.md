# Prompt 24 export: progress (delete at the end)

Branch: `feat/24-export` from `main` (`feat/21-tabs` was merged as #33 and no longer exists on the remote).

## Done
- Branch + this file.

## Next
- Finish step 0 audit (app side: forms, dialogs, toolbar, Settings, tabs), then part A.

## Audit (differences from the prompt text)
- `project.notes` is THE guitar transcription (no per-track notes); audio tracks are never exported.
- `staff::layout(&[Note], &[Measure], &StaffOptions{key, beat_rule, guitar_octave})`; 8vb/strict live in `UiState.guitar_8vb` / `UiState.strict_beats` (session.rs:416 builds the options). Layout has no string/fret: look up by `StaffNote.id` in `project.notes`.
- Layout: `StaffEvent {measure, beat_pos, duration, rest, notes, graces, ...}`, `tuplets` (event indices), `links` (HammerOn/PullOff/Slide/Bend + label), 24 ticks per quarter in the layout vs 48 in `core`.
- Techniques in model: Slide, Bend, Harmonic, PalmMute, Tie, Dead, PinchHarmonic; `vibrato` is a separate bool field (prompt 23 merged); `legato: Option<LegatoLink{kind, from}>` on the destination; `grace_of: Option<GraceNote{main, kind}>`; `Measure::let_ring`.
- No title/artist field in `Project`; track names exist (`Track::name`), no project name in the model.
- Export toolbar button is a disabled stub (toolbar.rs:177).
