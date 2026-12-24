# Synth lab progress (prompt 34, branch feat/34-synth-lab)

- [x] Reference capture (dev/tests/unit/audio/parity.f32; `CAPTURE_PARITY=1` rewrites it)
- [x] A: SoundSet + synth refactor + tests
- [ ] B: lab window
- [ ] C: save/load, Rust export, soundsets
- [ ] D: docs

Linux setup: `apt-get install libasound2-dev`.

## Decisions
- Sparse `id -> value` maps for tone, amp and performance (no serde on core); one `PARAMS` table.
- Tap defaults to today's sound (empty set), not to hammer: bit-identical wins.

- `SoundSet::default()` (not a const `DEFAULT`); defaults are `DEFAULT_ARTS` / `DEFAULT_INSTRUMENTS` tables in `sound.rs`.
- Player: `set_instrument(name)`, `set_sound_set(Arc<SoundSet>)`. `render_offline(notes, &set, instrument, ..)`.

## Next
B + C together: pure logic in dev/demos/src/lab.rs (figures, copy ops, changed view, Rust export, loudness), window in examples/synth_lab.rs.
