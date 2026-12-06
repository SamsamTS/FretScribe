# Prompt 26 progress
Base: main (999eba5). Branch feat/26-fixes-alt-grace.
## Done
- A: auto-fit policy from Session (cause: toolbar path hard-coded Keep; header used Alt-inverted policy). Tests in core edit + app session. Note: TimePos ticks, Keep drifts <=~5 ms, tests use 0.01 tolerance.
- B: DRAW_START_PX/SEC in spectro/pointer.rs (8 px, 0.12 s), pure draw_may_begin, tests updated.
- C: cause confirmed: fixed Area id keeps last size (long toast after Saved was 48 px wide, wrapped; shrank each cycle). Fix: id from toast texts, show_toasts() in app.rs.
- D: tracks/region.rs `handles` (left drag, 8 px zones registered after the strip widgets so they win), called at the end of lane show. Snapping on lanes = toolbar toggle XOR Ctrl (overview has no Ctrl; it uses toggle XOR Alt: left as is, to revisit in E). No screenshot taken (no GL run).
- E: Alt gating in note_editor/input.rs collect + editor.alt_hides + spectro pointer + lanes notes_hidden; region snapping Ctrl inverts toggle (lanes AND overview). Offset-drag Alt (no sync snap) kept. Not viewed in a window.
- F: core note_to_grace/flip_grace_timing, perform delays main after Appoggiatura (existing perform test rewritten), actions+keys+button+to-grace icon (generator and README updated in the project docs, not in the repo). Model already represents Appoggiatura as N.start == M.start: no stop needed.
## Next
- G acceptance, delete this file
## Findings / decisions
