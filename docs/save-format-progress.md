# Prompt 23 progress (delete when done)

Spec: project doc `claude/23-save-format.md`. User's file: only in the session uploads; never commit it or anything from it.

Order: §2, §1, §3, §4, §5.

Done: §2, §1, §3, §4 (README too).
Next: smoke run, §5, CONTRACT_CHANGES, delete this file.

Design decisions:
- `core::wire` holds the serde helpers (omission, lenient reading).
- §1: `UiState` keeps its name (per-project state, plus speed, synth on/volume, reference track, per-track mix, `ever_saved`).
  `Settings` is shared as `Rc<RefCell<Settings>>`; no copies in `Session` or the ui widget states.
- §4: `app/writer.rs` (one queue, one `Throttle`); state and settings are read with `core::read_over`.
- §3: lossy also when recovering and the saved original on disk is lossy.
- §3/§1: on save, a stale `audio_path` takes the resolved path, so tracks still resolve after Save As elsewhere.
