# Prompt 33 progress (delete at the end)

Branch `feat/33-techniques-2` from `main` (prerequisite `feat/export-gp-format` is merged: `crates/export/src/gpif.rs` is on main).
Gate: `cargo fmt --all`, `cargo clippy --profile fast-test --workspace --all-targets`, `cargo test --profile fast-test --workspace`.
Warm-up build: `setsid nohup bash /tmp/warm.sh > /tmp/warm.log 2>&1 < /dev/null &` (needs `apt-get update && apt-get install -y libasound2-dev pkg-config`).

## Key audit (note keymap `keymap.rs` DEFAULTS + app globals)
- Taken in the note keymap: M X Y P V I L G H B 1-9 0, Ctrl+D/C/X/V/A/G/I, arrows, Tab, Enter, F2, Delete, Backspace.
- App globals use only Ctrl+S, Ctrl+Shift+S, Ctrl+T, Ctrl+O: plain S, D, O, T are free; B is held by Brush.
- Decision: O = ghost, T = slap cycle, S = slide button, D = brush (moves off B), B = bend. Nothing else has to be relocated.

## Parts
- [ ] A ghost notes
- [ ] B pre-bend
- [ ] C shift slide (+ dead slide ends)
- [ ] D tap / slap / pop
- [ ] E key/button semantics, Link split, brush/link independence
- [ ] F keys, icons, docs

## Decisions
(none yet)

## Next step
Part A: `Note::ghost`.
