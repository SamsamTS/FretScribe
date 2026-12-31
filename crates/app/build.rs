// The shared build script, and on Windows the icon of the .exe, rendered from the SVG.
#[path = "../../build.rs"]
mod shared;

use std::{env, fs, path::PathBuf};

use resvg::{tiny_skia, usvg};

const SVG: &str = "../ui/assets/logo/icon.svg";
const SIZES: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];

fn main() {
    shared::main();
    println!("cargo::rerun-if-changed={SVG}");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
    fs::write(out.join("icon.ico"), ico(&fs::read(SVG).expect("icon.svg"))).expect("icon.ico");
    let rc = out.join("icon.rc");
    fs::write(&rc, "1 ICON \"icon.ico\"\n").expect("icon.rc");
    embed_resource::compile(&rc, embed_resource::NONE).manifest_required().expect("the icon resource");
}

/// An .ico file with one PNG image per size.
fn ico(svg: &[u8]) -> Vec<u8> {
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default()).expect("icon.svg");
    let images = SIZES.map(|size| {
        let mut map = tiny_skia::Pixmap::new(size, size).expect("pixmap");
        let scale = size as f32 / tree.size().width();
        resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut map.as_mut());
        (size, map.encode_png().expect("png"))
    });
    // Header (reserved, type 1 = icon, count), one 16 byte entry per image, then the images.
    let mut ico: Vec<u8> = [0, 1, SIZES.len() as u16].into_iter().flat_map(u16::to_le_bytes).collect();
    let mut offset = 6 + 16 * SIZES.len() as u32;
    for (size, png) in &images {
        // 0 stands for 256; no palette; 1 plane, 32 bits.
        ico.extend([*size as u8, *size as u8, 0, 0, 1, 0, 32, 0]);
        ico.extend((png.len() as u32).to_le_bytes());
        ico.extend(offset.to_le_bytes());
        offset += png.len() as u32;
    }
    images.into_iter().for_each(|(_, png)| ico.extend(png));
    ico
}
