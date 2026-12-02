# Tabs (prompt 21) progress
Branch `feat/21-tabs`, base `1f4a4da`. Update in the commit it describes.

## Steps
- [x] 0 Audit (App/Screen, title_bar, tabs.rs, persist, autosave, store, settings, main)
- [x] 1 Tab list model + rules (pure, testable)
- [x] 2 (compiles; tests pending) App refactor: screen -> tabs; home/new/open rules; remove Home/Open buttons
- [x] 3 (code) One tab per project, Save As ids, recovery names/paths
- [x] 4 (code) Background tabs (pause, jobs, autosave, state, widget leaks)
- [x] 5 (code) Close flows, startup, recovery
- [x] 6 System clipboard notes
- [x] 7 Single instance
- [x] 8 Tests, docs, CONTRACT_CHANGES

## Next
Step 0.

## Findings

## Findings (step 0)
- Build: `cargo check -p fretscribe` (app pkg name); ALSA dev pkg needed (installed).
- ui already has `TabList<T>` (crates/ui/src/tabs.rs) and `title_bar::show` -> `TabEvent`; App does not use them yet (single `screen`).
- Design: `App { tabs: TabList<Tab> }`, `Tab { screen: Screen, ... }`; explicit tab-id params, no `self.screen`; poll/autosave/state for all tabs; `ui.push_id(tab_id)` + close popups on switch (egui `Id::unique` is global).
- Pure rules (open plan / duplicate detect / close queue) in app, unit-tested.
