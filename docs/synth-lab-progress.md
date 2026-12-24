# Synth lab progress (prompt 34, branch feat/34-synth-lab)

- [x] Reference capture (dev/tests/unit/audio/parity.f32; `CAPTURE_PARITY=1` rewrites it)
- [ ] A: SoundSet + synth refactor + tests
- [ ] B: lab window
- [ ] C: save/load, Rust export, soundsets
- [ ] D: docs

Linux setup: `apt-get install libasound2-dev`.

## Decisions
- Sparse `id -> value` maps for tone, amp and performance (no serde on core); one `PARAMS` table.
- Tap defaults to today's sound (empty set), not to hammer: bit-identical wins.

## Next
A: crates/audio/src/sound.rs.
