//! Left column of a lane: identity, mixer controls and sync controls of one track.

use egui::text::{CCursor, CCursorRange};
use egui::{pos2, vec2, Align, Align2, Color32, FontId, Key, Label, Modifiers, Rect, Response, RichText, Sense, Slider, TextEdit, Ui, UiBuilder};
use fretscribe_core::{Track, TrackRole};

use super::events::TrackEvent;
use super::geometry::strip_pitch_px;
use super::offset::{clamp_offset, format_offset, nudged, parse_offset};
use crate::note_editor::ActionButton;
use crate::view::LANE_HEADER_WIDTH;
use crate::{kit, theme};
use crate::kit::Tip as _;

const PAD: f32 = 4.0;
const NOT_AUDIBLE_OPACITY: f32 = 0.45;
const BASE_BG: Color32 = theme::PANEL_BG;
const ROLES: [(TrackRole, &str); 4] = [(TrackRole::Guitar, "Guitar"), (TrackRole::Bass, "Bass"), (TrackRole::Drums, "Drums"), (TrackRole::Other, "Other")];

pub struct HeaderParams<'a> {
    pub track: &'a Track,
    /// The offset to show: the live value while a drag is running.
    pub offset_sec: f64,
    pub is_source: bool,
    pub is_reference: bool,
    pub audible: bool,
    pub can_remove: bool,
    /// UI preference of the source track's menu; not part of the project.
    pub move_notes: &'a mut bool,
    pub tools: Option<&'a [ActionButton]>,
    pub sync: Option<&'a SyncView>,
}

/// The alignment of a track, shown in its offset popup.
#[derive(Clone, Debug, Default)]
pub struct SyncView {
    pub track: u64,
    pub running: bool,
    /// Offset and detail ("85% \u{b7} note"), best first.
    pub candidates: Vec<(f64, String)>,
    /// Opens the offset popup (an uncertain automatic alignment).
    pub open: bool,
}

pub struct HeaderOutput {
    pub events: Vec<TrackEvent>,
    pub grip: Response,
    pub offset_handle: Response,
}

pub fn opacity_for(audible: bool) -> f32 {
    if audible {
        1.0
    } else {
        NOT_AUDIBLE_OPACITY
    }
}

pub fn volume_text(volume: f32) -> String {
    if volume <= 0.0 {
        "-inf dB".to_owned()
    } else {
        format!("{:+.1} dB", 20.0 * volume.log10())
    }
}

/// A toolbar-style icon button (`on`: toggled look) filling `rect`.
fn icon_button(ui: &Ui, rect: Rect, salt: &str, name: &str, on: bool) -> Response {
    let response = ui.interact(rect, ui.scope_id().with(salt), Sense::click());
    kit::button_bg(ui, rect, response.hovered(), false, on, None, 6);
    kit::icon_at(ui, name, rect, 16.0);
    response
}

/// Opens the popup `salt` on a click of `anchor` and shows `add` while it is open.
fn dropdown(ui: &Ui, salt: &str, anchor: &Response, right: bool, open: bool, add: impl FnOnce(&mut Ui)) {
    let id = ui.scope_id().with(salt);
    if open {
        kit::open(ui.ctx(), id);
    } else if anchor.clicked() {
        kit::toggle(ui.ctx(), id);
    }
    kit::popup(ui, id, anchor, right, add);
}

const ROW_H: [f32; 2] = [26.0, 30.0];
const SQ: f32 = 24.0;

fn row_rect(content: Rect, row: usize, x: f32, width: f32) -> Rect {
    let top = if row == 0 { 0.0 } else { ROW_H[0] + 4.0 };
    Rect::from_min_size(pos2(content.left() + x, content.top() + top), vec2(width, ROW_H[row]))
}

/// A square of side `side` centred on row `row`, `x` from the content's left edge.
fn sq(content: Rect, row: usize, x: f32, side: f32) -> Rect {
    Rect::from_center_size(row_rect(content, row, x, side).center(), vec2(side, side))
}

/// A compact dropdown-style button; the caller opens its popup. Also draggable.
fn dd_button(ui: &Ui, rect: Rect, salt: &str, text: &str) -> Response {
    let r = ui.interact(rect, ui.scope_id().with(salt), Sense::click_and_drag());
    let edge = if r.hovered() { theme::BORDER_STRONG } else { theme::BORDER };
    let p = ui.painter_at(rect);
    p.rect(rect, egui::CornerRadius::same(theme::CONTROL_RADIUS), theme::INPUT_BG, egui::Stroke::new(1.0_f32, edge), egui::StrokeKind::Inside);
    p.text(pos2(rect.left() + 10.0, rect.center().y), Align2::LEFT_CENTER, text, FontId::proportional(12.0), theme::TEXT);
    kit::chevron(&p, pos2(rect.right() - 12.0, rect.center().y));
    r
}

fn role_icon(role: TrackRole) -> &'static str {
    match role {
        TrackRole::Guitar => "role-guitar",
        TrackRole::Bass => "role-bass",
        TrackRole::Drums => "role-drums",
        TrackRole::Other => "role-other",
    }
}

pub struct TrackHeader;

impl TrackHeader {
    /// `rect` is the whole header column of the lane; the controls sit in its top strip, one strip
    /// pitch tall, so they stay visible when the spectrogram is collapsed.
    pub fn show(ui: &mut Ui, rect: Rect, params: HeaderParams) -> HeaderOutput {
        let HeaderParams {
            track,
            offset_sec,
            is_source,
            is_reference,
            audible,
            can_remove,
            move_notes,
            tools,
            sync,
        } = params;
        let ui = &mut ui.new_child(
            UiBuilder::new()
                .id_salt(("track-header", track.id))
                .max_rect(rect),
        );
        let ppp = ui.ctx().pixels_per_point();
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, BASE_BG);
        painter.hline(rect.x_range(), rect.bottom() - 0.5, egui::Stroke::new(1.0_f32, theme::BORDER_STRONG));
        painter.rect_filled(Rect::from_min_size(rect.min, vec2(3.0, rect.height())), 0.0, if is_source { theme::accent() } else { theme::TEXT });

        ui.set_opacity(opacity_for(audible));
        let content = Rect::from_min_size(rect.min + vec2(PAD + 3.0, 2.0), vec2(LANE_HEADER_WIDTH - 2.0 * PAD - 3.0, strip_pitch_px(ppp) as f32 / ppp - 4.0));
        let cw = content.width();
        let mut events = Vec::new();
        let id = track.id;

        let grip_rect = Rect::from_center_size(pos2(content.left() + 7.0, content.top() + ROW_H[0] + 2.0), vec2(14.0, 24.0));
        kit::icon_at(ui, "grip", grip_rect, 20.0);
        let grip = ui.interact(grip_rect, ui.scope_id().with("grip"), Sense::drag()).on_hover_cursor(egui::CursorIcon::Grab);
        kit::icon_at(ui, role_icon(track.role), sq(content, 0, 18.0, SQ), 20.0);
        let star_rect = sq(content, 0, cw - 3.0 * SQ, SQ);
        let more_rect = sq(content, 0, cw - 2.0 * SQ, SQ);
        let chevron_rect = sq(content, 0, cw - SQ, SQ);

        let rename_id = ui.scope_id().with(("rename", id));
        let name_rect = row_rect(content, 0, 46.0, cw - 3.0 * SQ - 50.0);
        if let Some(mut text) = ui.data(|d| d.get_temp::<String>(rename_id)) {
            let edit_id = rename_id.with("edit");
            let response = ui.put(name_rect, TextEdit::singleline(&mut text).id(edit_id));
            if !response.has_focus() && !response.lost_focus() {
                response.request_focus();
            }
            if response.lost_focus() {
                let name = text.trim();
                if ui.input(|i| i.key_pressed(Key::Enter)) && !name.is_empty() && name != track.name {
                    events.push(TrackEvent::RenameRequested { id, name: name.to_owned() });
                }
                ui.data_mut(|d| d.remove::<String>(rename_id));
            } else {
                ui.data_mut(|d| d.insert_temp(rename_id, text));
            }
        } else {
            let label = Label::new(RichText::new(track.name.to_uppercase()).size(11.0).strong().color(theme::HINT)).truncate().sense(Sense::click());
            let named = ui.scope_builder(UiBuilder::new().max_rect(name_rect).layout(egui::Layout::left_to_right(Align::Center)), |ui| ui.add(label)).inner;
            if named.double_clicked() {
                ui.data_mut(|d| d.insert_temp(rename_id, track.name.clone()));
            }
        }

        if icon_button(ui, star_rect, "star", if is_reference { "star-filled" } else { "star" }, false).tip("Reference track for sync").clicked() {
            events.push(TrackEvent::SetReference(id));
        }
        if icon_button(ui, chevron_rect, "chevron", if track.spectrogram_collapsed { "chevron-right" } else { "chevron-down" }, false).tip("Show or hide the spectrogram").clicked() {
            events.push(TrackEvent::CollapseToggled(id));
        }
        let more = icon_button(ui, more_rect, "more", "more", false);
        let menu_id = ui.scope_id().with("menu");
        if more.clicked() {
            kit::toggle(ui.ctx(), menu_id);
        }
        kit::menu(ui, menu_id, &more, true, 230.0, |ui| {
            let mut close = false;
            if kit::item("Rename").show(ui) {
                ui.data_mut(|d| d.insert_temp(rename_id, track.name.clone()));
                close = true;
            }
            if kit::item("Set as reference").enabled(!is_reference).show(ui) {
                events.push(TrackEvent::SetReference(id));
                close = true;
            }
            if kit::item("Remove").enabled(can_remove).danger().show(ui) {
                events.push(TrackEvent::RemoveRequested(id));
                close = true;
            }
            kit::separator(ui);
            for (role, label) in ROLES {
                if kit::item(label).check(track.role == role).show(ui) {
                    events.push(TrackEvent::RoleChanged { id, role });
                    close = true;
                }
            }
            kit::separator(ui);
            if kit::item("Use for beat analysis").check(track.use_for_beats).show(ui) {
                events.push(TrackEvent::UseForBeatsChanged { id, on: !track.use_for_beats });
            }
            if kit::item("Use as transcription source").check(false).enabled(!is_source).show(ui) {
                events.push(TrackEvent::SetSource(id));
                close = true;
            }
            if is_source && kit::item("Move notes when the offset changes").check(*move_notes).show(ui) {
                *move_notes = !*move_notes;
            }
            if close {
                kit::close_current(ui.ctx());
            }
        });

        let mute = icon_button(ui, sq(content, 1, 18.0, 28.0), "mute", "mute", track.muted);
        if mute.tip("Mute").clicked() {
            events.push(TrackEvent::MuteToggled(id));
        }
        let solo = icon_button(ui, sq(content, 1, 48.0, 28.0), "solo", "solo", track.solo);
        let exclusive = solo.clicked() && ui.input(|i| i.modifiers.alt);
        if solo.tip("Solo (Alt+click: exclusive)").clicked() {
            events.push(TrackEvent::SoloToggled { id, exclusive });
        }
        let w = (cw - 82.0 - 4.0) / 2.0;
        let vol = dd_button(ui, row_rect(content, 1, 82.0, w), "vol", &volume_text(track.volume));
        let range = 0.0..=Track::MAX_VOLUME * 100.0;
        let mut wheeled = track.volume * 100.0;
        if kit::wheel_value(ui, &vol, &mut wheeled, &range, 5.0, false) {
            events.push(TrackEvent::VolumeChanged { id, volume: wheeled / 100.0 });
        }
        dropdown(ui, "vol-popup", &vol.clone().tip("Volume (scroll to change)"), false, false, |ui| {
            kit::style_slider(ui);
            ui.spacing_mut().slider_width = 150.0;
            let mut percent = track.volume * 100.0;
            let slider = ui.add(Slider::new(&mut percent, range.clone()).show_value(false).trailing_fill(true));
            if slider.double_clicked() {
                events.push(TrackEvent::VolumeChanged { id, volume: 1.0 });
            } else if slider.changed() | kit::wheel_value(ui, &slider, &mut percent, &range, 5.0, false) {
                events.push(TrackEvent::VolumeChanged { id, volume: percent / 100.0 });
            }
        });

        let move_with = is_source && *move_notes;
        let offset_handle = dd_button(ui, row_rect(content, 1, 82.0 + w + 4.0, w), "offset", &format_offset(offset_sec))
            .tip("Click for sync options, drag to move the audio")
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        dropdown(ui, "off-popup", &offset_handle, true, sync.is_some_and(|v| v.open), |ui| {
            ui.horizontal(|ui| {
                let cell = |ui: &mut Ui, w: f32| ui.allocate_exact_size(vec2(w, ROW_H[1]), Sense::hover()).0;
                let field = cell(ui, 86.0);
                offset_field(ui, field, id, offset_sec, move_with, &mut events);
                ui.add_enabled_ui(!is_reference, |ui| {
                    let auto = cell(ui, ROW_H[1]);
                    if icon_button(ui, auto, "auto", "auto-sync", false).tip("Auto sync: estimate the offset against the reference track").clicked() {
                        events.push(TrackEvent::SyncRequested(id));
                    }
                });
                let reset = cell(ui, ROW_H[1]);
                if icon_button(ui, reset, "reset", "reset-offset", false).tip("Reset the offset to 0").clicked() {
                    events.push(TrackEvent::OffsetChanged { id, offset_sec: 0.0, move_notes: move_with });
                }
            });
            if let Some(v) = sync.filter(|v| v.running || !v.candidates.is_empty()) {
                // As wide as the offset row: items otherwise take all the width a popup offers.
                ui.set_max_width(ui.min_rect().width());
                kit::separator(ui);
                if v.running {
                    kit::busy_row(ui, "Aligning\u{2026}");
                }
                for (sec, detail) in v.candidates.iter().filter(|_| !v.running) {
                    if kit::item(&format_offset(*sec)).check((sec - offset_sec).abs() < 5e-4).shortcut(detail).show(ui) {
                        events.push(TrackEvent::OffsetChanged { id, offset_sec: *sec, move_notes: move_with });
                    }
                }
            }
        });
        if let Some(tools) = tools {
            let free = Rect::from_min_max(
                pos2(content.left(), content.bottom() + 4.0),
                pos2(content.right(), rect.bottom() - 4.0),
            );
            if free.height() >= kit::BUTTON {
                tool_grid(ui, free, id, tools, &mut events);
            }
        }
        HeaderOutput {
            events,
            grip,
            offset_handle,
        }
    }
}

fn tool_grid(ui: &mut Ui, area: Rect, id: u64, tools: &[ActionButton], events: &mut Vec<TrackEvent>) {
    let mut ui = ui.new_child(UiBuilder::new().id_salt(("tools", id)).max_rect(area));
    ui.set_clip_rect(ui.clip_rect().intersect(area));
    ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
    let groups = if tools.len() == crate::note_editor::GROUPS.iter().sum::<usize>() { crate::note_editor::GROUPS.to_vec() } else { vec![tools.len()] };
    kit::tool_panel(&mut ui, area.width(), &groups, |ui, i| {
        let b = &tools[i];
        if ui.add_enabled_ui(b.enabled, |ui| kit::ibtn(ui, b.icon, &b.tooltip, false)).inner.clicked() {
            events.push(TrackEvent::NoteAction(b.action));
        }
    });
}

fn offset_field(
    ui: &mut Ui,
    rect: Rect,
    id: u64,
    offset_sec: f64,
    move_notes: bool,
    events: &mut Vec<TrackEvent>,
) {
    let state_id = ui.scope_id().with(("offset-text", id));
    let edit_id = state_id.with("edit");
    let editing = ui.memory(|m| m.has_focus(edit_id));
    let mut text = if editing { ui.data(|d| d.get_temp::<String>(state_id)).unwrap_or_else(|| format_offset(offset_sec)) } else { format_offset(offset_sec) };
    ui.painter().rect_filled(rect, egui::CornerRadius::same(theme::CONTROL_RADIUS), theme::INPUT_BG);
    let response = ui.put(rect, TextEdit::singleline(&mut text).id(edit_id).frame(egui::Frame::NONE).align(egui::Align2::CENTER_CENTER).font(FontId::proportional(13.0)));
    let edge = if response.has_focus() { theme::accent() } else { theme::BORDER };
    ui.painter().rect_stroke(rect, egui::CornerRadius::same(theme::CONTROL_RADIUS), egui::Stroke::new(1.0_f32, edge), egui::StrokeKind::Inside);
    if response.gained_focus() {
        if let Some(mut state) = TextEdit::load_state(ui.ctx(), edit_id) {
            state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(text.chars().count()))));
            state.store(ui.ctx(), edit_id);
        }
    }
    let commit = |sec: f64, events: &mut Vec<TrackEvent>| events.push(TrackEvent::OffsetChanged { id, offset_sec: clamp_offset(sec), move_notes });
    if response.has_focus() {
        for (key, direction) in [(Key::ArrowUp, 1), (Key::ArrowDown, -1)] {
            let modifiers = ui.input(|i| i.modifiers);
            if ui.input_mut(|i| i.consume_key(modifiers, key)) {
                let sec = nudged(offset_sec, direction, modifiers.shift, modifiers.ctrl || modifiers.command);
                commit(sec, events);
                text = format_offset(sec);
            }
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            response.surrender_focus();
            ui.data_mut(|d| d.remove::<String>(state_id));
        } else {
            ui.data_mut(|d| d.insert_temp(state_id, text));
        }
    } else if response.lost_focus() {
        if ui.input(|i| i.key_pressed(Key::Enter)) {
            if let Some(sec) = parse_offset(&text) {
                commit(sec, events);
            }
        }
        ui.data_mut(|d| d.remove::<String>(state_id));
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/ui/tracks/header.rs"]
mod tests;
