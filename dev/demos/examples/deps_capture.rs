//! Temporary (prompt 35): dumps the built-in LUTs into the folder given as argument.
fn main() -> std::io::Result<()> {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_default());
    for l in fretscribe_analysis::Lut::builtins() {
        let rgba: Vec<u8> = (0..256).flat_map(|i| l.color(i as f32 / 255.0)).collect();
        std::fs::write(dir.join(format!("lut_{}", l.name)), rgba)?;
    }
    Ok(())
}
