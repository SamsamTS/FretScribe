# Prompt 23 progress (delete when done)

Spec: project doc `claude/23-save-format.md`. User's file: only in the session uploads; never commit it or anything from it.

Order: §2, §1, §3, §4, §5.

Done: §2, §3, §1 (the state file itself is read and written in §4).
Next: §4, then §5, CONTRACT_CHANGES, README.

Design decisions:
- `core::wire` holds the serde helpers (omission, lenient reading).
- §4: read state/settings field by field with one generic merge in `core::wire` over a base value (state: the new-project defaults); the lenient attrs in `ui/toolbar_layout.rs` then go.
- §1: `UiState` keeps its name (per-project state, plus speed, synth on/volume, reference track, per-track mix, `ever_saved`).
  `Settings` is shared as `Rc<RefCell<Settings>>`; no copies in `Session` or the ui widget states.
- §4: one background writer (generalised `AutosaveWorker`), collapsing jobs per path, deletions included; one throttle type for state and settings.
- §3: lossy also when recovering and the saved original on disk is lossy.
- §3/§1: on save, a stale `audio_path` takes the resolved path, so tracks still resolve after Save As elsewhere.
