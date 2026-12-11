# Prompt 30 progress (delete at the end)

Branch `feat/30-popup-theme` from `main` (c7e1634).

## Status
- [x] A inventory
- [x] B tokens + `theme::apply` (ppp re-apply hook per context; test `theme.rs`)
- [~] C kit widgets: `ui/src/popups.rs` (re-exported by `kit`): open-stack, `menu`/`item`/`separator`/`section_label`/`list_rows`, `popup`, `popover`, `Modal` + `Btn`/`button`/`button_row`, `Tip` trait + `tooltip_at`, `toasts`. `kit::dropdown`/`Field::dropdown` already use `menu` + `list_rows`. Also `checkbox`, `segmented`, `input`, `Modal::blocking`. Missing: keymap shortcuts in tooltips, toolbar group dropdown in the stack.
- [x] D convert sites
- [ ] E tests
- [ ] docs (CONTRACT_CHANGES, CONVENTIONS, THEME_CONTRACT), delete this file

## Not in the code (prompt list vs `main`)
- Repeat conflict dialog and the measure header repeats popup: prompt 28 is not on `main` (no `Repeat` in core).
- Tuning editor: no window; tuning is a toolbar `text_field` + preset `dropdown` (toolbar.rs:430).
- Overview and ruler menus: none (no context menu or popup in `overview/` or `spectro/`).
- Staff right click (`StaffViewEvent::NoteContext`) only selects; no menu.
- No `egui::ComboBox` anywhere: "dropdowns" are `kit::dropdown` / `Field::dropdown` (both draw `kit::menu_rows`).

## Inventory
Kinds: W = `egui::Window` via `theme::dialog`/`theme::modal`, P = `kit::popup` (egui `Popup`, `Frame::popup`), CM = `Response::context_menu` (egui menu), A = custom `Area`, D = `kit::dropdown`/`Field::dropdown` (P + `menu_rows`), T = tooltip, X = toast.
"Theme" = takes its look from `theme` tokens (Y), only from egui `Visuals` set by `theme::apply` (V), or ad hoc (N).

### Dialogs (all W; none has a scrim; none is per tab except through `Session` state)
| | Site | File | Theme | Modal |
|---|---|---|---|---|
| [x] | Unsaved changes | app.rs `confirm_ui` | V (`dialog_frame`) | modal, centred |
| [x] | Unsupported content (lossy file) | app.rs `lossy_dialog` | V + accent stroke on default | modal |
| [x] | Missing audio ("Locate audio file...") | app.rs `missing_audio_dialog` | V | not modal (dialog, centred) |
| [x] | Recovered work (autosave recovery) | app.rs `recovery_dialog` | V | modal |
| [x] | Colour map folder (missing LUT dir) | app.rs `lut_dir_dialog` | V | modal |
| [x] | Import form | import_form.rs `show` (`selectable_value`, `checkbox`) | V | modal |
| [x] | Export form | export_form.rs `show` | V | modal |
| [x] | Exact edit | editor.rs `exact_window` (`Grid`, `TextEdit`, `DragValue`) | V | not modal, has close X |
| [x] | Delete measure? | editor.rs `confirm_delete` | V | modal |
| [x] | Sync candidates ("Align 'x'") | editor.rs `sync_window` | V | not modal, draggable |
| [x] | Detected tempo | editor.rs `tempo_window` | V | not modal, draggable |
| [x] | Reference pitch (detect result) | editor.rs `pitch_window` | V | not modal, draggable |
| [x] | New project form (full screen panel, not a window) | form_ui.rs `show` | Y (+ ad hoc shadow) | screen |

### Popovers and menus
| | Site | File | Kind | Theme |
|---|---|---|---|---|
| [x] | Measure header tempo / signature field popups | grid/header.rs `field_popup` | P | V |
| [x] | Measure header overflow ("More") | grid/header.rs `Item::Overflow` + `structure_menu` | P, egui `Button`s | V |
| [x] | Barline context menu (structure + auto-fit) | grid/mod.rs `context_menu` | CM | V |
| [x] | Barline drag tooltip | grid/mod.rs (`Area` + `Frame::popup`) | A (tooltip) | V |
| [x] | Track header menu (rename, reference, remove, role radios, beat checkbox, source) | tracks/header.rs `dropdown("menu")` | P | V |
| [x] | Track volume popup | tracks/header.rs `vol-popup` | P | V |
| [x] | Track offset popup (auto sync, reset) | tracks/header.rs `off-popup` | P | V |
| [x] | Rename field | tracks/header.rs (`rename_id`, inline TextEdit) | inline | V |
| [x] | Tab string/fret menu | tab_view/mod.rs (`Area` + `Frame::menu`) + tab_view/menu.rs | A | V + string colours |
| [x] | Tab strip context menu (close, others, right) | title_bar/strip.rs | CM | V |
| [x] | Home recent tile context menu | home.rs | CM | V |
| [x] | Toolbar group title context menu ("Reset toolbar layout") | toolbar/frame.rs | CM | V |
| [x] | Toolbar collapsed group dropdown (nested popups inside) | toolbar/frame.rs `dropdown` (`Area`) | A | Y + ad hoc shadow |
| [x] | Toolbar slider popovers: speed, gamma, Q, synth mix, focus strength | toolbar.rs `Field::popup` + `slider_popup` | P | V |
| [x] | Toolbar dropdowns: snap division, colour map, synth sound | toolbar.rs `Field::dropdown` | D | Y (`menu_rows`) |
| [x] | Toolbar tuning presets | toolbar.rs `kit::dropdown` | D | Y |
| [x] | Form dropdowns: time signature, instrument, tuning preset, tempo estimates, track role | form_ui.rs `kit::dropdown` | D | Y |
| [x] | Import form segmented choices (merge, bars) | import_form.rs `selectable_value` | inline | V |

Window chrome `Area`s that are not popups (no change): title_bar resize zones, editor `notation_grid` area, layer painters (seek line, pitch labels, notation lines, note overlay).

### Tooltips (T) [x] all `kit::Tip` (`tip`; "Name (keys)" is split, keys in the hint colour; the keymap tooltips have that form); were plain `on_hover_text`, styled by egui from `Visuals` only
kit.rs `labelled` (every `ibtn`/`Field`) and `text_field` tip; title_bar/strip.rs (tabs, new tab, arrows), title_bar/mod.rs caption buttons; tracks/header.rs (star, chevron, mute, solo, volume, offset, auto, reset); grid/header.rs `chip` + measure start; note_editor/buttons.rs; toolbar/frame.rs group chip; toolbar.rs (levels, capo, many via kit); import_form.rs; form_ui.rs chips; home.rs warning. Shortcut part: only as text in the label today ("New tab (Ctrl+N)", "Play / pause (Space)").

### Toasts (X)
- [x] app.rs `show_toasts` (now `kit::toasts`; kinds: Success for Saved/Exported/Imported/aligned, Warning for "Not imported/exported", Error, Info) (`Area` + `Frame::popup().fill(PANEL_BG)`, error = `ERROR` text). Source: `Session::toast(text, error)` / `App::toast`. Kind today: info or error only.
- note_editor/overlay.rs: short command message painted at the pointer (not a popup; out of scope).

## `theme::apply` today
Sets: `override_text_color`, `panel_fill`, `window_fill` (PANEL_BG; dialogs override to WINDOW_BG), `extreme_bg_color`, `faint_bg_color`, `window_stroke`, `window_corner_radius` (14), `hyperlink_color`, `selection`, `widgets.{noninteractive,inactive,hovered,active,open}.{bg_fill,weak_bg_fill,bg_stroke,fg_stroke,corner_radius}` (8), text styles, `selectable_labels`.
Missing (Part B): `window_shadow`, `popup_shadow`, `menu_corner_radius`, `menu_margin`, tooltip frame (egui uses `Frame::popup` = `window_fill`/`window_stroke`/`menu_corner_radius`), `interact_size`/`button_padding` for 30 px items, `window_margin`, separator colour (`widgets.noninteractive.bg_stroke`).

## Decisions
- `interact_size` stays egui's: globally it is the min height of every horizontal row and panel. egui buttons round to odd heights at ppp 1 (29/31), so they cannot be 30: every menu and list goes through `kit::item` (exactly `px(ITEM_H)`); `button_padding` = (8, 6) for stray egui buttons.
- `window_fill` = `POPUP_BG` (egui popups, menus, tooltips by default); dialogs use `theme::dialog_frame` (`DIALOG_BG`). Tooltips need `kit::Tip` (egui frames them with `Frame::popup`, no hook).
- 1 px lines: `theme::line`/`px` round to whole physical pixels (1 px at 1.25, 2 px at 1.5 and 2.0).
- `kit::text_field` now consumes the Enter/Escape it uses (callers still see `KEY_USED`).
- Escape in the stack is taken at the start of the pass unless a text field has the focus (the field cancels first, the next Escape closes).
- Keep `ERROR` (#E55B5B), not the mockup's #E5606E (prompt: reuse existing error).

- Dialogs: all `kit::Modal`. Pending the author's DRAFT answer: Exact edit, Reference pitch and Missing audio are non-blocking (`blocking(false)`, no scrim, centred); Sync candidates and Detected tempo are blocking. Their candidate rows pick on click (as the old per-row buttons did); Escape = Keep offset 0 / Cancel.
- `theme::dialog`/`theme::modal` and `kit::enter_escape` deleted.

- Context menus: `kit::context_menu` (stack popup at the pointer) + `kit::close_current`. Track menu's checkboxes/radios are check items ("Remove", "Delete measure" in the danger colour). Tab string menu keeps its own `Area` state, frame and rows from the kit (`Item::color` for string colours).
- Toolbar collapsed-group dropdown is a stack entry (`kit::show_area`): its child dropdowns and popovers are its children; outside click / Escape come from the stack.
- Measure header tempo/signature popups: `kit::popover`. Slider popups and track volume/offset popups: `kit::popup` (popup frame, no title).

- Layers (author's report: seek line and pitch labels over dialogs): egui draws a layer painter that is not a registered area after every area of its order. Modals are `Foreground` and moved to top each frame; the `Foreground` painters (seek line, note overlay) go through `kit::overlay_painter`, which registers them as pass-through areas so popups and modals cover them; `Middle` painters are under `Foreground` anyway. Popups open over a modal are lifted after it. Shortcut gating uses `kit::modal_shown` (it used to look for `Middle` windows).
- Import form: "Bars that do not add up" choices on their own line.

## Next
Part E tests (kit render + behaviour + colour guard + Xvfb screenshots), then docs and cleanup.

## Feedback round 2
- Sync candidates, detected tempo and reference pitch are dropdown lists under their buttons (pitch has "440.0 Hz Default"); sync candidates show in the track's offset popup. Results are cached by their inputs (`Session::analyses`); the spinner shows inside the popup, auto-fit shows it on its button.
- `Modal`: keys ignored on the first frame, `.anchor(rect)` (exact edit beside the note, now blocking), body height never shrinks while open; export keeps the MusicXML section's space, import greys the tuning checkbox.
