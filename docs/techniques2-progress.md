# Prompt 33 progress (delete at the end)

Branch `feat/33-techniques-2` from `main` (prerequisite `feat/export-gp-format` is merged: `crates/export/src/gpif.rs` is on main).
Gate: `cargo fmt --all`, `cargo clippy --profile fast-test --workspace --all-targets`, `cargo test --profile fast-test --workspace`.
Warm-up build: `setsid nohup bash /tmp/warm.sh > /tmp/warm.log 2>&1 < /dev/null &` (needs `apt-get update && apt-get install -y libasound2-dev pkg-config`).

## Key audit (note keymap `keymap.rs` DEFAULTS + app globals)
- Taken in the note keymap: M X Y P V I L G H B 1-9 0, Ctrl+D/C/X/V/A/G/I, arrows, Tab, Enter, F2, Delete, Backspace.
- App globals use only Ctrl+S, Ctrl+Shift+S, Ctrl+T, Ctrl+O: plain S, D, O, T are free; B is held by Brush.
- Decision: O = ghost, T = slap cycle, S = slide button, D = brush (moves off B), B = bend. Nothing else has to be relocated.

## Parts
- [x] A ghost notes (gate passes; `.gp` ghost = `<AntiAccent>Normal</AntiAccent>` from the user's sample)
- [ ] B pre-bend: DONE core (`GraceKind::PreBend`, `add_pre_bend`, `can_pre_bend`, `remove_pre_bend`, perform skips it, moves keep it at the main's start), `NoteAction::Bend` (B; keymap: Brush now D, Shift+D flips) + Bend button + icons bend/prebend, editor draws from one note and a second B places the pre-bend. TODO: export (MusicXML, GP5, `.gp` from the new form), import, tests, docs
- [ ] C shift slide (+ dead slide ends)
- [ ] D tap / slap / pop
- [ ] E key/button semantics, Link split, brush/link independence
- [ ] F keys, icons, docs

## Decisions
- Format `revision` stays 0 (CONVENTIONS: it only moves after the first release), though the prompt says bump.
- Icon generator `gen_icons_techniques.py` lives only in the project docs, not the repo: extended copy kept in /home/claude/icons, upload to the project at the end of part F.
- Pre-bend: a 1-tick grace at the main's start, no link, never played (the main keeps the bent pitch); moving it only changes pitch; Dead/harmonic refuse it. B transitions: two notes none -> link -> link+pre-bend -> none; one note with link: -> link+pre-bend -> none; pre-bend only -> none; one plain note: draws a bend, second B (while drawing) places the pre-bend. Older readers drop the unknown grace kind (persist).
- GP5 grace ghost: warning only.
- Pre-bend drawing done: spectro arrow, staff arrow on the main head (grace not a mark), tab arrow + no grace number (solver groups grace + main on one bend class, so the main shows the fretted fret). Not looked at in the real window.

## Next step
Part B exports (MusicXML pre-bend, GP5 bend points, `.gp` mapping onto the existing graph, needs the user's pre-bend samples to confirm) and import of the new form; then B docs.
