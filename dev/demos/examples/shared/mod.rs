//! Code shared by examples (a folder without `main.rs`, so not an example itself).

use eframe::egui;

/// Call every frame with a frame counter: after `at` frames, saves the window to `path` and closes it.
pub fn screenshot_then_close(ctx: &egui::Context, path: &std::path::Path, frames: &mut u32, at: u32) {
    *frames += 1;
    if *frames == at {
        let (close, path) = (ctx.clone(), path.to_path_buf());
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
            let rgba: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
            if let Err(e) = image::save_buffer(path, &rgba, img.width() as u32, img.height() as u32, image::ColorType::Rgba8) {
                eprintln!("{e}");
            }
            close.send_viewport_cmd(egui::ViewportCommand::Close);
        })));
    }
    ctx.request_repaint();
}
