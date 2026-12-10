//! Home screen: a wrapping grid of project tiles (New Project first, then the recents).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use egui::epaint::StrokeKind;
use egui::text::LayoutJob;
use egui::{Align2, Color32, ColorImage, Context, CornerRadius, CursorIcon, FontId, Galley, Mesh, Painter, Pos2, Rect, ScrollArea, Sense, Shape, Stroke, TextFormat, TextureHandle, TextureOptions, Ui, Vec2};
use fretscribe_ui::theme;

use crate::settings::{RecentProject, Settings};
use fretscribe_ui::kit::Tip as _;

const TILE: f32 = 176.0;
const GAP: f32 = 16.0;
const PAD: f32 = 12.0;
const THUMB_H: f32 = 84.0;
/// Tiles before the recents: New Project, Open, Import.
const FIXED_TILES: usize = 3;
const LOGO_MAX_W: f32 = 420.0;
const BANNER_PAD: f32 = 32.0;
const SECS_PER_DAY: u64 = 86_400;
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HomeAction {
    NewProject,
    OpenDialog,
    ImportDialog,
    Open(PathBuf),
    RemoveRecent(PathBuf),
    RevealInFolder(PathBuf),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileStatus {
    Ok,
    MissingProject,
    MissingAudio,
}

impl TileStatus {
    fn warning(self) -> Option<&'static str> {
        match self {
            Self::Ok => None,
            Self::MissingProject => Some("Project file not found"),
            Self::MissingAudio => Some("Audio file not found"),
        }
    }
}

/// Days since 1970-01-01 to (year, month 1..=12, day 1..=31), proleptic Gregorian.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// UTC calendar day: "Today", "Yesterday" or "12 Nov 2026"; empty for an unknown time.
fn date_label(unix: u64, now: u64) -> String {
    let (day, today) = (unix / SECS_PER_DAY, now / SECS_PER_DAY);
    match today.checked_sub(day) {
        _ if unix == 0 => String::new(),
        Some(0) => "Today".to_owned(),
        Some(1) => "Yesterday".to_owned(),
        _ => {
            let (y, m, d) = civil_from_days(day as i64);
            format!("{d} {} {y}", MONTHS[m as usize - 1])
        }
    }
}

fn columns(available: f32) -> usize {
    (((available + GAP) / (TILE + GAP)).floor() as usize).max(1)
}

/// Mirrored waveform bars as (x offset, half height); one per byte, at least one pixel tall.
fn thumb_bars(bytes: &[u8], width: f32, height: f32) -> Vec<(f32, f32)> {
    let step = width / bytes.len().max(1) as f32;
    bytes.iter().enumerate().map(|(i, &b)| ((i as f32 + 0.5) * step, (f32::from(b) / 255.0 * height / 2.0).max(1.0))).collect()
}

fn fit_text(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping { max_width: width, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    job.sections[0].format = TextFormat { color, ..job.sections[0].format.clone() };
    ui.fonts_mut(|f| f.layout_job(job))
}

fn draw_tile(ui: &mut Ui, resp: &egui::Response) -> Rect {
    let rect = resp.rect;
    let radius = CornerRadius::same(theme::PANEL_RADIUS);
    let edge = if resp.hovered() { theme::accent() } else { theme::BORDER };
    ui.painter().rect(rect, radius, theme::PANEL_BG, Stroke::new(1.0_f32, edge), StrokeKind::Inside);
    rect
}

/// A tile with a drawn icon above its label; the icon closure gets the painter and the icon centre.
fn action_tile(ui: &mut Ui, label: &str, icon: impl FnOnce(&Painter, Pos2, Stroke)) -> egui::Response {
    let resp = ui.allocate_exact_size(Vec2::splat(TILE), Sense::click()).1.on_hover_cursor(CursorIcon::PointingHand);
    let rect = draw_tile(ui, &resp);
    icon(ui.painter(), rect.center() - Vec2::new(0.0, 10.0), Stroke::new(3.0_f32, theme::accent()));
    let font = FontId::new(14.0, theme::medium());
    ui.painter().text(Pos2::new(rect.center().x, rect.bottom() - 36.0), Align2::CENTER_CENTER, label, font, theme::TEXT);
    resp
}

fn plus_icon(p: &Painter, c: Pos2, stroke: Stroke) {
    p.hline(c.x - 18.0..=c.x + 18.0, c.y, stroke);
    p.vline(c.x, c.y - 18.0..=c.y + 18.0, stroke);
}

fn folder_icon(p: &Painter, c: Pos2, stroke: Stroke) {
    let body = Rect::from_center_size(c + Vec2::new(0.0, 4.0), Vec2::new(44.0, 30.0));
    let r = CornerRadius::same(4);
    p.rect_stroke(body, r, stroke, egui::epaint::StrokeKind::Middle);
    p.add(Shape::line(vec![body.left_top() + Vec2::new(0.0, 6.0), body.left_top() + Vec2::new(0.0, -6.0), body.left_top() + Vec2::new(14.0, -6.0), body.left_top() + Vec2::new(19.0, 0.0)], stroke));
}

fn import_icon(p: &Painter, c: Pos2, stroke: Stroke) {
    p.vline(c.x, c.y - 20.0..=c.y + 8.0, stroke);
    p.add(Shape::line(vec![c + Vec2::new(-10.0, -2.0), c + Vec2::new(0.0, 8.0), c + Vec2::new(10.0, -2.0)], stroke));
    p.add(Shape::line(vec![c + Vec2::new(-20.0, 8.0), c + Vec2::new(-20.0, 18.0), c + Vec2::new(20.0, 18.0), c + Vec2::new(20.0, 8.0)], stroke));
}

fn recent_tile(ui: &mut Ui, recent: &RecentProject, status: TileStatus, now: u64) -> egui::Response {
    let mut resp = ui.allocate_exact_size(Vec2::splat(TILE), Sense::click()).1.on_hover_cursor(CursorIcon::PointingHand);
    let rect = draw_tile(ui, &resp);
    let inner = rect.shrink(PAD);
    let thumb = Rect::from_min_size(inner.min, Vec2::new(inner.width(), THUMB_H));
    let painter = ui.painter();
    painter.rect_filled(thumb, CornerRadius::same(theme::CONTROL_RADIUS), theme::INPUT_BG);
    let mid = thumb.center().y;
    match recent.thumbnail.as_deref().filter(|t| !t.is_empty()) {
        Some(bytes) => {
            let inset = thumb.shrink2(Vec2::new(8.0, 6.0));
            let bar = Stroke::new((inset.width() / bytes.len() as f32 * 0.6).clamp(1.0, 4.0), theme::accent().gamma_multiply(0.85));
            for (x, half) in thumb_bars(bytes, inset.width(), inset.height()) {
                painter.vline(inset.left() + x, mid - half..=mid + half, bar);
            }
        }
        None => {
            painter.hline(thumb.left() + 8.0..=thumb.right() - 8.0, mid, Stroke::new(1.0_f32, theme::BORDER_STRONG));
        }
    }
    let name_y = thumb.bottom() + 10.0;
    let name = fit_text(ui, &recent.name, FontId::new(14.0, theme::medium()), theme::TEXT, inner.width());
    let date = fit_text(ui, &date_label(recent.last_opened_unix, now), FontId::new(12.0, FontId::default().family), theme::HINT, inner.width());
    let date_y = name_y + name.size().y + 2.0;
    ui.painter().galley(Pos2::new(inner.left(), name_y), name, theme::TEXT);
    ui.painter().galley(Pos2::new(inner.left(), date_y), date, theme::HINT);
    if let Some(warning) = status.warning() {
        let centre = thumb.right_top() + Vec2::new(-16.0, 16.0);
        let painter = ui.painter();
        painter.circle_filled(centre, 10.0, theme::ERROR);
        painter.text(centre, Align2::CENTER_CENTER, "!", FontId::new(13.0, theme::medium()), Color32::WHITE);
        resp = resp.tip(warning);
    }
    resp
}

fn logo_texture(ctx: &Context) -> Option<TextureHandle> {
    let id = fretscribe_ui::kit::uid("fretscribe_logo");
    if let Some(t) = ctx.data(|d| d.get_temp::<TextureHandle>(id)) {
        return Some(t);
    }
    let img = image::load_from_memory_with_format(theme::LOGO_PNG, image::ImageFormat::Png).ok()?.into_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let tex = ctx.load_texture("logo", ColorImage::from_rgba_unmultiplied(size, img.as_raw()), TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}

/// Logo size for the available width, keeping the texture's aspect ratio.
fn logo_size(available: f32, aspect: f32) -> Vec2 {
    let w = (available * 0.7).clamp(1.0, LOGO_MAX_W);
    Vec2::new(w, w * aspect)
}

/// Full-width band fading from a faint logo-blue glow into the window colour, with the logo centred.
fn banner(ui: &mut Ui) {
    let tex = logo_texture(ui.ctx());
    let aspect = tex.as_ref().map_or(0.28, |t| t.size()[1] as f32 / t.size()[0] as f32);
    let logo = logo_size(ui.available_width(), aspect);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), logo.y + 2.0 * BANNER_PAD), Sense::hover());
    let (top, bottom) = (theme::WINDOW_BG.lerp_to_gamma(theme::LOGO_GLOW, 0.3), theme::WINDOW_BG);
    let mut mesh = Mesh::default();
    for (pos, color) in [(rect.left_top(), top), (rect.right_top(), top), (rect.right_bottom(), bottom), (rect.left_bottom(), bottom)] {
        mesh.colored_vertex(pos, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(mesh);
    if let Some(tex) = tex {
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        ui.painter().image(tex.id(), Rect::from_center_size(rect.center(), logo), uv, Color32::WHITE);
    }
}

pub fn show_home(ui: &mut Ui, settings: &Settings, status: Option<&HashMap<PathBuf, TileStatus>>, now_unix: u64) -> Option<HomeAction> {
    let mut action = None;
    let mut recents: Vec<&RecentProject> = settings.recent.iter().collect();
    recents.sort_by_key(|r| std::cmp::Reverse(r.last_opened_unix));
    ui.spacing_mut().item_spacing.y = 0.0;
    banner(ui);
    ScrollArea::vertical().auto_shrink([false; 2]).show(ui, |ui| {
        // A side margin keeps the floating scroll bar off the last column.
        let cols = columns(ui.available_width() - 2.0 * GAP);
        let left = ((ui.available_width() - (cols as f32 * (TILE + GAP) - GAP)) / 2.0).max(0.0);
        ui.spacing_mut().item_spacing = Vec2::splat(GAP);
        ui.add_space(GAP);
        let total = recents.len() + FIXED_TILES;
        for row in (0..total).step_by(cols) {
            ui.horizontal(|ui| {
                ui.add_space(left);
                for i in row..(row + cols).min(total) {
                    match i {
                        0 if action_tile(ui, "New Project", plus_icon).clicked() => action = Some(HomeAction::NewProject),
                        1 if action_tile(ui, "Open", folder_icon).clicked() => action = Some(HomeAction::OpenDialog),
                        2 if action_tile(ui, "Import", import_icon).clicked() => action = Some(HomeAction::ImportDialog),
                        0..=2 => {}
                        _ => {
                            let recent = recents[i - FIXED_TILES];
                            let resp = recent_tile(ui, recent, status.and_then(|m| m.get(&recent.path)).copied().unwrap_or(TileStatus::Ok), now_unix);
                            if resp.clicked() {
                                action = Some(HomeAction::Open(recent.path.clone()));
                            }
                            fretscribe_ui::kit::context_menu(&resp, |ui| {
                                let items = [("Remove from list", HomeAction::RemoveRecent(recent.path.clone())), ("Reveal in folder", HomeAction::RevealInFolder(recent.path.clone()))];
                                for (label, act) in items {
                                    if fretscribe_ui::kit::item(label).show(ui) {
                                        action = Some(act);
                                        fretscribe_ui::kit::close_current(ui.ctx());
                                    }
                                }
                            });
                        }
                    }
                }
            });
        }
    });
    action
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/app/home.rs"]
mod tests;
