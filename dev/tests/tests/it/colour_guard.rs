//! UI chrome takes its colours from `ui::theme` only.

use std::path::{Path, PathBuf};

/// Non-chrome colours: notation, spectrogram, lanes, grid and overview palettes, the logo, the stored accent.
const ALLOWED: &[&str] = &[
    "crates/ui/src/theme.rs",
    "crates/ui/src/overview/",
    "crates/ui/src/staff_view/",
    "crates/ui/src/tab_view/",
    "crates/ui/src/spectro/",
    "crates/ui/src/grid/style.rs",
    "crates/ui/src/tracks/lane.rs",
    "crates/ui/src/note_editor/overlay.rs",
    "crates/app/src/editor.rs",
    "crates/app/src/app.rs",
    "crates/app/src/home.rs",
];

const PATTERNS: &[&str] = &["Color32::from_rgb(", "from_rgba_unmultiplied(", "Color32::from_gray("];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn hex_colour(line: &str) -> bool {
    line.match_indices("0x").any(|(i, _)| {
        let digits = line[i + 2..].chars().take_while(char::is_ascii_hexdigit).count();
        digits == 6 && line[..i].contains("Color32")
    })
}

#[test]
fn chrome_colours_come_from_the_theme() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    rust_files(&root.join("crates"), &mut files);
    assert!(files.len() > 50);
    let mut offenders = Vec::new();
    for file in files {
        let rel = file.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        if ALLOWED.iter().any(|a| rel.starts_with(a)) {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        for (n, line) in text.lines().enumerate() {
            if PATTERNS.iter().any(|p| line.contains(p)) || hex_colour(line) {
                offenders.push(format!("{rel}:{}: {}", n + 1, line.trim()));
            }
        }
    }
    assert!(offenders.is_empty(), "colours outside ui::theme (add a token, or allow-list a non-chrome file):\n{}", offenders.join("\n"));
}
