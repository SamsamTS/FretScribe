# Brush stroke (prompt 27) progress
Branch: feat/27-brush-stroke (from main 86c0ac3; prompt 26 merged).
- [x] A core (model, stroke.rs, notation collapse + arpeggio flag, tests)
- [ ] B drawing
- [ ] C input
- [ ] D export/import
Next: B drawing (spectro arrow+hit, staff/tab sign), ui consumers below.
## Audit (consumers of grace_of; strokes exempt via `Note::grace()` = real graces only, `Note::stroke()`)
- core DONE: grace.rs (all ops), perform.rs (delays, velocity, ends-before-main, auto vibrato), ring.rs, links.rs (ties_end, link_of, dashed, tied; strokes rejected `LinkError::Stroke`), overlap.rs, edit.rs `with_grace_notes` (no cascade; `remove_note_set` runs `repair_strokes`), persist.rs dangling (repair).
- notation DONE via `collapse_strokes` at staff::layout (events carry `arpeggio`) and `.grace()` in tab solve. TODO ui note_editor/{grace_entry,modify,action,editor,clip,buttons,keymap}, spectro/glyphs.rs, tab_view/draw.rs; export/score.rs; import/{place,score}.rs
- Note: CURRENT_REVISION stays 0 (code comment: until first release); snapshot updated.
