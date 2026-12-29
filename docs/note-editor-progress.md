# Prompt 36 progress (branch feat/36-note-editor-redesign, from main)
Baseline gate on main: green (Linux needs libasound2-dev).

## Checklist
- [x] Part A: spectro/paint.rs (constants, note + link painter), glyphs geometry, layering (notes painted in grid::bars_painter after bar lines), tests, perf, demo
- [ ] Part B: (x) cosmetic links, right-drag remove, refine clamp, edge zones; ( ) B/S/H/L while drawing
- [ ] Docs: CONVENTIONS, CONTRACT_CHANGES

## Decisions
- Links all become `Glyph::Link` (legato, grace connection, pre-bend included), geometry pure in `glyphs.rs`.
- Draw-time link type: retype the plan's first link (no `plan_draw` signature change).
- All popups are Order::Foreground, so the bar layer keeps notes below them.

Next: draw-time link keys (editor.rs `dead_draw` -> DrawOpts), tests, perf numbers, docs.
