# Prompt 36 progress (branch feat/36-note-editor-redesign, from main)
Baseline gate on main: green (Linux needs libasound2-dev).

## Checklist
- [x] Part A: spectro/paint.rs (constants, note + link painter), glyphs geometry, layering (notes painted in grid::bars_painter after bar lines), tests, perf, demo
- [x] Part B: all implemented and tested
- [ ] Docs: CONVENTIONS, CONTRACT_CHANGES

## Decisions
- Links all become `Glyph::Link` (legato, grace connection, pre-bend included), geometry pure in `glyphs.rs`.
- Draw-time link type: retype the plan's first link (no `plan_draw` signature change).
- All popups are Order::Foreground, so the bar layer keeps notes below them.

Next: perf numbers vs main (use a worktree, not stash), CONVENTIONS and CONTRACT_CHANGES, final check.
