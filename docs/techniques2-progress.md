# Prompt 33 progress (delete at the end)

Branch `feat/33-techniques-2` from `main` (prerequisite `feat/export-gp-format` is merged: `crates/export/src/gpif.rs` is on main).
Gate: `cargo fmt --all`, `cargo clippy --profile fast-test --workspace --all-targets`, `cargo test --profile fast-test --workspace`.
Warm-up build: `setsid nohup bash /tmp/warm.sh > /tmp/warm.log 2>&1 < /dev/null &` (needs `apt-get update && apt-get install -y libasound2-dev pkg-config`).

## Key audit (note keymap `keymap.rs` DEFAULTS + app globals)
- Taken in the note keymap: M X Y P V I L G H B 1-9 0, Ctrl+D/C/X/V/A/G/I, arrows, Tab, Enter, F2, Delete, Backspace.
- App globals use only Ctrl+S, Ctrl+Shift+S, Ctrl+T, Ctrl+O: plain S, D, O, T are free; B is held by Brush.
- Decision: O = ghost, T = slap cycle, S = slide button, D = brush (moves off B), B = bend. Nothing else has to be relocated.

## Parts
- [x] A ghost notes (gate passes; `.gp` ghost left out with a warning, awaiting a Guitar Pro 7 sample)
- [ ] B pre-bend
- [ ] C shift slide (+ dead slide ends)
- [ ] D tap / slap / pop
- [ ] E key/button semantics, Link split, brush/link independence
- [ ] F keys, icons, docs

## Decisions
- Format `revision` stays 0 (CONVENTIONS: it only moves after the first release), though the prompt says bump.
- Icon generator `gen_icons_techniques.py` lives only in the project docs, not the repo: extended copy kept in /home/claude/icons, upload to the project at the end of part F.
- `.gp` ghost: warning only; GP5 grace ghost: warning only.

## Next step
Part B: audit grace code (`GraceKind`, `grace_of`, cascades), then pre-bend.
