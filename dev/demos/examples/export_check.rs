//! Checks that each measure's event durations (rests included) add up to its length.
//! `cargo run -p fretscribe-demos --example export_check -- file.fretscribe [--loose | outdir]`
use fretscribe_core::{load_project, TICKS_PER_BEAT as TPB};
use fretscribe_notation::staff::{layout, StaffOptions};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let p = load_project(a[1].as_ref()).unwrap().project;
    let opts = StaffOptions { beat_rule: !a.contains(&"--loose".into()), ..StaffOptions::default() };
    let lay = layout(&p.notes, &p.measures, &opts);
    for m in &lay.measures {
        let evs: Vec<_> = lay.events.iter().filter(|e| e.measure == m.index).collect();
        let sum: i64 = evs.iter().map(|e| e.duration.ticks()).sum();
        let beats: f64 = evs.iter().map(|e| e.duration_beats).sum();
        let want = m.time_sig.numerator as i64 * 4 * TPB / m.time_sig.denominator as i64;
        if m.has_content && sum != want {
            let d: Vec<String> =
                evs.iter().map(|e| format!("{}{}{}{}", if e.rest { "r" } else { "" }, e.duration.ticks(), if e.duration.triplet { "t" } else { "" }, if e.whole_measure { "W" } else { "" })).collect();
            println!("measure {} ({}/{}): sum {} want {} beats {:.3} content {} events {:?}", m.index, m.time_sig.numerator, m.time_sig.denominator, sum, want, beats, m.has_content, d);
        }
    }
    if let Some(dir) = a.get(2).filter(|d| !d.starts_with("--")) {
        let o = fretscribe_export::ExportOptions::default();
        std::fs::write(format!("{dir}/out.musicxml"), fretscribe_export::export_musicxml(&p, &o).bytes).unwrap();
    }
    println!("{} measures, {} events", lay.measures.len(), lay.events.len());
}
