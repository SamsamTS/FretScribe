# Prompt 36 progress (branch feat/36-note-editor-redesign, from main)
Baseline gate on main: green (Linux needs libasound2-dev).

## Checklist
- [x] Part A: spectro/paint.rs (constants, note + link painter), glyphs geometry, layering (notes painted in grid::bars_painter after bar lines), tests, perf, demo
- [x] Part B: all implemented and tested
- [x] Docs: CONVENTIONS, CONTRACT_CHANGES

## Decisions
- Links all become `Glyph::Link` (legato, grace connection, pre-bend included), geometry pure in `glyphs.rs`.
- Draw-time link type: retype the plan's first link (no `plan_draw` signature change).
- All popups are Order::Foreground, so the bar layer keeps notes below them.

Perf (2000 notes, 2560x540, release, run+tessellate): static 7.4 -> 5.2 ms, scrolling 8.6 -> 9.5 ms (main -> branch).
Done.
