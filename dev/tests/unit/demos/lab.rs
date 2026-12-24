use super::*;
use fretscribe_audio::sound::{param_index, DEFAULT_INSTRUMENTS};
use fretscribe_core::perform::{Articulation, Attack};

fn audition(figure: Figure, variant: Variant) -> Audition {
    Audition { figure, variant, tuning: 0, string: 1, fret: 5, velocity: None }
}

#[test]
fn every_figure_goes_through_the_performance() {
    let set = SoundSet::default();
    let notes = |f| played(&set, &audition(f, Variant::Single)).0;
    for &(figure, name) in Figure::ALL {
        let n = notes(figure);
        assert!(!n.is_empty() && n.iter().all(|n| n.string == 1), "{name}");
    }
    assert_eq!(notes(Figure::Hammer)[1].attack, Attack::Hammer);
    assert_eq!(notes(Figure::Pull)[1].attack, Attack::PullOff);
    assert!(notes(Figure::Grace)[0].grace && notes(Figure::Ghost)[0].ghost);
    assert_eq!(notes(Figure::Dead)[0].kind, Articulation::Dead);
    assert_eq!(notes(Figure::Pop)[0].kind, Articulation::Pop);
    assert_eq!(notes(Figure::Tap)[0].kind, Articulation::Tap);
    for f in [Figure::Vibrato, Figure::SlideLegato, Figure::SlideShift, Figure::Bend] {
        assert!(!notes(f)[0].pitch_curve.is_empty(), "{f:?}");
    }
    let pre = notes(Figure::PreBend);
    assert_eq!((pre.len(), pre[0].midi), (1, 45 + 7));

    let sweep = played(&set, &audition(Figure::Normal, Variant::Sweep)).0;
    assert_eq!(sweep.iter().map(|n| n.fret).collect::<Vec<_>>(), (0..=TOP_FRET).collect::<Vec<_>>());
    let chord = played(&set, &audition(Figure::Normal, Variant::Chord)).0;
    assert_eq!(chord.iter().map(|n| n.string).collect::<Vec<_>>(), [1, 2, 3]);
    assert_eq!(played(&set, &audition(Figure::Normal, Variant::Phrase)).0.len(), 4);
    let loud = Audition { velocity: Some(33), ..audition(Figure::Slap, Variant::Single) };
    assert!(played(&set, &loud).0.iter().all(|n| n.velocity == 33));
}

#[test]
fn loudness_is_relative_to_a_normal_note() {
    let levels = levels(&SoundSet::default(), "Acoustic", &audition(Figure::Normal, Variant::Single), 16_000);
    let of = |name| levels.figures.iter().find(|f| f.0 == name).unwrap().1;
    assert_eq!(of("Normal"), [0.0; 4]);
    assert!(of("Ghost")[0] < -4.0 && of("Dead")[2] < -20.0);
    assert_eq!(levels.strings.len(), 6);
    assert_eq!(levels.strings[1], [0.0; 4]);
}

fn edited() -> SoundSet {
    SoundSet::default()
        .without_instrument("Overdrive")
        .with_instrument("Nylon", Some("Acoustic"))
        .with(Some("Nylon"), Layer::Low(0), "brightness", Some(Change::Set(0.2)))
        .with(Some("Electric clean"), Layer::Base, "sustain", None)
        .with(Some("Distortion"), Layer::Art(Art::Ghost), "damping", Some(Change::Mix { to: 0.5, amount: 0.25 }))
        .with(None, Layer::Art(Art::Slap), "click_level", Some(Change::Set(3.0)))
        .with(None, Layer::Base, "ghost_percent", Some(Change::Set(55.0)))
}

/// Reads back `rust_export`'s own lines.
fn run(code: &str) -> SoundSet {
    let text = |s: &str| s.split('"').nth(1).map(str::to_owned);
    let number = |s: &str| -> f64 { s.trim_matches(|c: char| !c.is_ascii_digit() && c != '-').parse().unwrap() };
    code.lines().skip(1).fold(SoundSet::default(), |set, line| {
        let (call, args) = line.trim().trim_start_matches('.').split_once('(').unwrap();
        let args: Vec<&str> = args[..args.len() - 1].split(", ").collect();
        match call {
            "without_instrument" => set.without_instrument(&text(args[0]).unwrap()),
            "with_instrument" => set.with_instrument(&text(args[0]).unwrap(), text(args[1]).as_deref()),
            _ => {
                let layer = match args[1] {
                    "Layer::Base" => Layer::Base,
                    l if l.starts_with("Layer::Low") => Layer::Low(number(l) as u8),
                    l if l.starts_with("Layer::High") => Layer::High(number(l) as u8),
                    l => Layer::Art(*Art::ALL.iter().find(|a| l.ends_with(&format!("Art::{a:?})"))).unwrap()),
                };
                let rest = args[3..].join(", ");
                let value = rest.split(['(', ':']).map(str::to_owned).collect::<Vec<_>>();
                let change = match () {
                    () if rest == "None" => None,
                    () if rest.contains("Mix") => Some(Change::Mix { to: number(value[value.len() - 2].split(',').next().unwrap()), amount: number(value.last().unwrap()) }),
                    () if rest.contains("Mul") => Some(Change::Mul(number(value.last().unwrap()))),
                    () if rest.contains("Add") => Some(Change::Add(number(value.last().unwrap()))),
                    () => Some(Change::Set(number(value.last().unwrap()))),
                };
                set.with(text(args[0]).as_deref(), layer, &text(args[2]).unwrap(), change)
            }
        }
    })
}

#[test]
fn the_rust_export_rebuilds_the_set() {
    assert_eq!(rust_export(&SoundSet::default()), "SoundSet::default()\n");
    let set = edited();
    assert_eq!(run(&rust_export(&set)), set, "{}", rust_export(&set));
    assert_eq!(differences(&set).iter().filter(|d| d.instrument.as_deref() == Some("Electric clean")).count(), 1);
}

#[test]
fn duplicate_copy_rename_and_delete() {
    let mut set = SoundSet::default();
    let sustain = |set: &SoundSet, i| set.value(Addr { inst: Some(i), layer: Layer::Base, param: param_index("sustain") }).0;
    let copy = duplicate(&mut set, 1, false);
    let child = duplicate(&mut set, 1, true);
    assert_eq!((sustain(&set, copy), sustain(&set, child)), (8.0, 8.0));
    assert!(set.instruments[copy].parent.is_none() && set.instruments[child].name != set.instruments[copy].name);

    set.set(Addr { inst: Some(1), layer: Layer::Low(0), param: param_index("damping") }, Some(Change::Set(0.3)));
    copy_layer(&mut set, (1, Layer::Low(0)), (1, Layer::High(5)));
    assert_eq!(set.instruments[1].strings["5"].high, set.instruments[1].strings["0"].low);
    copy_layer(&mut set, (0, Layer::Art(Art::Normal)), (1, Layer::Art(Art::Ghost)));
    assert!(set.instruments[1].articulations.is_empty());

    rename(&mut set, 1, "Tele");
    assert_eq!(set.instruments[child].parent.as_deref(), Some("Tele"));
    rename(&mut set, 1, "Acoustic");
    assert_eq!(set.instruments[1].name, "Tele");
    let resolved = set.value(Addr { inst: Some(child), layer: Layer::Low(0), param: param_index("damping") }).0;
    delete(&mut set, 1);
    let child = child - 1;
    assert_eq!((sustain(&set, child), set.instruments[child].parent.clone()), (8.0, None));
    assert_eq!(set.value(Addr { inst: Some(child), layer: Layer::Low(0), param: param_index("damping") }).0, resolved);
}

#[test]
fn the_example_sets_load_cleanly() {
    for (name, _) in DEFAULT_INSTRUMENTS {
        let file = name.replace(' ', "_").to_lowercase() + ".soundset.json";
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("soundsets").join(file);
        let (set, issues) = load(&path).unwrap();
        assert_eq!((issues, set.instruments.len()), (Vec::new(), 1));
        let original = SoundSet::default();
        assert_eq!(set.instruments[0], original.instruments[original.index_of(name).unwrap()]);
    }
}
