//! Temporary (prompt 22): dumps the built-in palettes into the given directory.
use fretscribe_analysis::Lut;

fn main() -> std::io::Result<()> {
    let out = std::path::PathBuf::from(std::env::args_os().nth(1).unwrap_or_else(|| "capture".into()));
    std::fs::create_dir_all(&out)?;
    for lut in Lut::builtins() {
        std::fs::write(out.join(format!("lut_{}.rgba", lut.name)), lut.colors.concat())?;
    }
    Ok(())
}
