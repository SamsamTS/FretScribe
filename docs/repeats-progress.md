# Prompt 28 progress (delete at the end)

Spec: project doc `claude/28-repeats.md`; look: `mockups/repeats-v2.html` (v3 = nesting, out of scope).
Branch `feat/28-repeats` from `main`.

## Audit (part A)
- `insert_measure`: previous measure's tempo/signature; every later barline moves by its duration. `delete_measure`: the reverse, deletes notes starting there (confirmation), cuts notes ending there.
- `delta` stores the measure list whole: new `Measure` fields are undoable as they are. Save: `wire` lenient + omit defaults, `CURRENT_REVISION`, `format_shape.txt`.
- Numbers shown: header (index+1-ignored_head), barline drag tooltip, exact popup (`exact.rs`, ignores the head), `MeasureLocked` message, MusicXML/GP5 writers. Staff and tab show none.
- Edit measures mode gates every header edit except let ring; repeat edits follow (buttons only in that mode, `↻` and pass labels always shown).
- Also touch: `replace_measures` (keep repeat fields by id), `cover_audio` (keep repeat measures), split/merge, `import::place`.

## Decisions / deviations
- Extra field `repeat_pass: u8` (pass of each occurrence in a section, 0 outside). Without it passes are ambiguous.
- A section is the run of measures with `repeat_pass > 0`; markers sit on the first/last measure in score order.
- Score order: merge of the passes, start first, end last, ties by first appearance.
- A pass cannot be emptied (unchecking its only measure is refused).
- Promoting a copy moves the notes and keeps their ids (links stay valid).
- A copy keeps its own signature/tempo (fill never changes the grid); expansion clips to it. A copy inserted by `set_pass` takes the source's signature.
- Repeat edits keep notes with the grid (no note policy).

## Done / next
- A, B, C done (`core/src/repeat.rs`, tests `dev/tests/unit/core/repeat.rs`). No revision bump (conventions: stays 0 before release). Icons: gen_icons_header.py updated (copy back to the project doc at the end, with icons/README.md). D done (views draw `Session::shown`, the expanded project; pointer times folded in `editor::note_editing`). Not done in D: lane marquee over copies, feedback overlay shift (ghost is shifted), edit flash, Xvfb screenshot. E done (session performance reads `view_project()`). Next: F.
