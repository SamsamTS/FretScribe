# Prompt 30 progress (delete at the end)

Branch `feat/30-popup-theme` from `main` (c7e1634).

## Status
- [x] A inventory
- [x] B tokens + `theme::apply` (ppp re-apply hook per context; test `theme.rs`)
- [~] C kit widgets: `ui/src/popups.rs` (re-exported by `kit`): open-stack, `menu`/`item`/`separator`/`section_label`/`list_rows`, `popup`, `popover`, `Modal` + `Btn`/`button`/`button_row`, `Tip` trait + `tooltip_at`, `toasts`. `kit::dropdown`/`Field::dropdown` already use `menu` + `list_rows`. Missing: `segmented`, `checkbox`, keymap shortcuts in tooltips, toolbar group dropdown in the stack.
- [ ] D convert sites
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
| [ ] | Unsaved changes | app.rs `confirm_ui` | V (`dialog_frame`) | modal, centred |
| [ ] | Unsupported content (lossy file) | app.rs `lossy_dialog` | V + accent stroke on default | modal |
| [ ] | Missing audio ("Locate audio file...") | app.rs `missing_audio_dialog` | V | not modal (dialog, centred) |
| [ ] | Recovered work (autosave recovery) | app.rs `recovery_dialog` | V | modal |
| [ ] | Colour map folder (missing LUT dir) | app.rs `lut_dir_dialog` | V | modal |
| [ ] | Import form | import_form.rs `show` (`selectable_value`, `checkbox`) | V | modal |
| [ ] | Export form | export_form.rs `show` | V | modal |
| [ ] | Exact edit | editor.rs `exact_window` (`Grid`, `TextEdit`, `DragValue`) | V | not modal, has close X |
| [ ] | Delete measure? | editor.rs `confirm_delete` | V | modal |
| [ ] | Sync candidates ("Align 'x'") | editor.rs `sync_window` | V | not modal, draggable |
| [ ] | Detected tempo | editor.rs `tempo_window` | V | not modal, draggable |
| [ ] | Reference pitch (detect result) | editor.rs `pitch_window` | V | not modal, draggable |
| [ ] | New project form (full screen panel, not a window) | form_ui.rs `show` | Y (+ ad hoc shadow) | screen |

### Popovers and menus
| | Site | File | Kind | Theme |
|---|---|---|---|---|
| [ ] | Measure header tempo / signature field popups | grid/header.rs `field_popup` | P | V |
| [ ] | Measure header overflow ("More") | grid/header.rs `Item::Overflow` + `structure_menu` | P, egui `Button`s | V |
| [ ] | Barline context menu (structure + auto-fit) | grid/mod.rs `context_menu` | CM | V |
| [ ] | Barline drag tooltip | grid/mod.rs (`Area` + `Frame::popup`) | A (tooltip) | V |
| [ ] | Track header menu (rename, reference, remove, role radios, beat checkbox, source) | tracks/header.rs `dropdown("menu")` | P | V |
| [ ] | Track volume popup | tracks/header.rs `vol-popup` | P | V |
| [ ] | Track offset popup (auto sync, reset) | tracks/header.rs `off-popup` | P | V |
| [ ] | Rename field | tracks/header.rs (`rename_id`, inline TextEdit) | inline | V |
| [ ] | Tab string/fret menu | tab_view/mod.rs (`Area` + `Frame::menu`) + tab_view/menu.rs | A | V + string colours |
| [ ] | Tab strip context menu (close, others, right) | title_bar/strip.rs | CM | V |
| [ ] | Home recent tile context menu | home.rs | CM | V |
| [ ] | Toolbar group title context menu ("Reset toolbar layout") | toolbar/frame.rs | CM | V |
| [ ] | Toolbar collapsed group dropdown (nested popups inside) | toolbar/frame.rs `dropdown` (`Area`) | A | Y + ad hoc shadow |
| [ ] | Toolbar slider popovers: speed, gamma, Q, synth mix, focus strength | toolbar.rs `Field::popup` + `slider_popup` | P | V |
| [ ] | Toolbar dropdowns: snap division, colour map, synth sound | toolbar.rs `Field::dropdown` | D | Y (`menu_rows`) |
| [ ] | Toolbar tuning presets | toolbar.rs `kit::dropdown` | D | Y |
| [ ] | Form dropdowns: time signature, instrument, tuning preset, tempo estimates, track role | form_ui.rs `kit::dropdown` | D | Y |
| [ ] | Import form segmented choices (merge, bars) | import_form.rs `selectable_value` | inline | V |

Window chrome `Area`s that are not popups (no change): title_bar resize zones, editor `notation_grid` area, layer painters (seek line, pitch labels, notation lines, note overlay).

### Tooltips (T): all plain `on_hover_text`, styled by egui from `Visuals` only
kit.rs `labelled` (every `ibtn`/`Field`) and `text_field` tip; title_bar/strip.rs (tabs, new tab, arrows), title_bar/mod.rs caption buttons; tracks/header.rs (star, chevron, mute, solo, volume, offset, auto, reset); grid/header.rs `chip` + measure start; note_editor/buttons.rs; toolbar/frame.rs group chip; toolbar.rs (levels, capo, many via kit); import_form.rs; form_ui.rs chips; home.rs warning. Shortcut part: only as text in the label today ("New tab (Ctrl+N)", "Play / pause (Space)").

### Toasts (X)
- app.rs `show_toasts` (`Area` + `Frame::popup().fill(PANEL_BG)`, error = `ERROR` text). Source: `Session::toast(text, error)` / `App::toast`. Kind today: info or error only.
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

## Next
Commit B+C kit, then Part D: convert sites (start with app.rs dialogs to `Modal`, then menus, popovers, tooltips, toasts).
