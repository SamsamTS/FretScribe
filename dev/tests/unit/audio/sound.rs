use super::*;
use crate::testutil::{played, rms, RATE};
use crate::NoteSynth;
use fretscribe_core::perform::Articulation;
use fretscribe_core::PitchRef;

fn at(inst: usize, layer: Layer, id: &str) -> Addr {
    Addr { inst: Some(inst), layer, param: param_index(id) }
}

fn child(set: &mut SoundSet, parent: &str) -> usize {
    set.instruments.push(Instrument { name: "Child".to_owned(), parent: Some(parent.to_owned()), ..Instrument::default() });
    set.instruments.len() - 1
}

fn tone(set: &SoundSet, inst: usize, string: u8, fret: u8, arts: &[Art], id: &str) -> f32 {
    set.resolve().instruments[inst].tone(string, fret, arts.iter().copied())[param_index(id)]
}

#[test]
fn ids_are_unique_and_defaults_in_range() {
    for (i, p) in PARAMS.iter().enumerate() {
        assert_eq!(param_index(p.id), i);
        assert_eq!(p.clamp(p.default), p.default, "{}", p.id);
        assert_eq!(p.scope == Scope::Tone, i < TONES);
        assert_eq!(p.scope == Scope::Amp, (TONES..TONES + AMPS).contains(&i));
        assert_eq!(p.access.is_some(), p.scope == Scope::Perform);
    }
}

#[test]
fn every_parameter_reads_back_what_is_set() {
    let mut set = SoundSet::default();
    for (i, p) in PARAMS.iter().enumerate() {
        let a = at(0, Layer::Base, p.id);
        let v = p.clamp((p.min + p.max) / 2.0).round().clamp(p.min, p.max);
        set.set(a, Some(Change::Set(v)));
        assert_eq!(set.get(a), Some(Change::Set(v)), "{}", p.id);
        match p.access {
            Some((get, _)) => assert_eq!(get(&set.perform_tuning()), v, "{}", p.id),
            None => assert_eq!(set.value(a).0, v, "{i}"),
        }
        set.set(a, None);
        assert_eq!(set.get(a), None);
    }
}

#[test]
fn a_base_change_reaches_derived_articulations_and_instruments_until_overridden() {
    let mut set = SoundSet::default();
    let kid = child(&mut set, "Acoustic");
    set.set(at(0, Layer::Base, "brightness"), Some(Change::Set(0.8)));
    assert_eq!(tone(&set, kid, 0, 0, &[], "brightness"), 0.8);
    assert_eq!(tone(&set, kid, 0, 0, &[Art::HammerOn], "brightness"), 0.4);
    assert_eq!(set.value(at(kid, Layer::Base, "brightness")).1, Source::At(0, Layer::Base));

    // Shared, then the parent's, then the child's change wins; it replaces rather than stacks.
    let p = param_index("brightness");
    assert_eq!(set.change(Some(kid), Art::HammerOn, p), Some((Change::Mul(0.5), Source::Default)));
    set.set(Addr { inst: None, layer: Layer::Art(Art::HammerOn), param: p }, Some(Change::Mul(0.25)));
    assert_eq!(tone(&set, kid, 0, 0, &[Art::HammerOn], "brightness"), 0.2);
    set.set(at(0, Layer::Art(Art::HammerOn), "brightness"), Some(Change::Set(0.3)));
    assert_eq!(tone(&set, kid, 0, 0, &[Art::HammerOn], "brightness"), 0.3);
    set.set(at(kid, Layer::Art(Art::HammerOn), "brightness"), Some(Change::Mul(1.0)));
    assert_eq!(tone(&set, kid, 0, 0, &[Art::HammerOn], "brightness"), 0.8);
    set.set(at(kid, Layer::Base, "brightness"), Some(Change::Set(0.1)));
    assert_eq!(tone(&set, kid, 0, 0, &[], "brightness"), 0.1);
    assert_eq!(tone(&set, 0, 0, 0, &[], "brightness"), 0.8);
}

#[test]
fn the_four_changes() {
    assert_eq!(Change::Mul(0.5).apply(4.0), 2.0);
    assert_eq!(Change::Add(1.0).apply(4.0), 5.0);
    assert_eq!(Change::Set(7.0).apply(4.0), 7.0);
    assert_eq!(Change::Mix { to: 8.0, amount: 0.25 }.apply(4.0), 5.0);
    for kind in [Kind::Mul, Kind::Add, Kind::Set, Kind::Mix] {
        assert_eq!((Change::neutral(kind, 4.0).apply(4.0), Change::neutral(kind, 4.0).kind()), (4.0, kind));
    }
}

#[test]
fn strings_interpolate_by_fret_and_inherit_from_the_nearest() {
    let mut set = SoundSet::default();
    set.set(at(0, Layer::Low(1), "damping"), Some(Change::Set(0.1)));
    set.set(at(0, Layer::High(1), "damping"), Some(Change::Set(0.3)));
    set.set(at(0, Layer::Low(1), "brightness"), Some(Change::Set(0.1)));
    set.set(at(0, Layer::High(1), "brightness"), Some(Change::Set(0.9)));
    set.set(at(0, Layer::Low(4), "damping"), Some(Change::Set(0.4)));
    assert_eq!(tone(&set, 0, 1, 0, &[], "damping"), 0.1);
    assert_eq!(tone(&set, 0, 1, TOP_FRET, &[], "damping"), 0.3);
    assert!((tone(&set, 0, 1, 12, &[], "damping") - 0.2).abs() < 1e-6);
    assert!((tone(&set, 0, 1, 12, &[], "brightness") - 0.3).abs() < 1e-6, "log scale");
    assert_eq!(tone(&set, 0, 0, 0, &[], "damping"), 0.1);
    assert_eq!(tone(&set, 0, 2, 0, &[], "damping"), 0.1);
    assert_eq!(tone(&set, 0, 3, 0, &[], "damping"), 0.4);
    assert_eq!(tone(&set, 0, 200, 200, &[], "damping"), 0.3, "out of range is the last string's top");
    assert_eq!(set.value(at(0, Layer::Low(2), "damping")).1, Source::At(0, Layer::Low(1)));
}

#[test]
fn files_round_trip_and_a_sparse_one_resolves_like_the_full_one() {
    let mut set = SoundSet::default();
    set.set(at(2, Layer::High(3), "damping"), Some(Change::Set(0.25)));
    set.set(at(1, Layer::Art(Art::Ghost), "gain"), Some(Change::Mix { to: 0.5, amount: 0.5 }));
    set.set(at(0, Layer::Base, "velocity"), Some(Change::Set(90.0)));
    let (loaded, issues) = SoundSet::from_json(&set.to_json()).unwrap();
    assert_eq!((&loaded, issues), (&set, Vec::new()));
    assert_eq!(set.to_json(), loaded.to_json());

    let (partial, issues) = SoundSet::from_json(r#"{"name":"x"}"#).unwrap();
    assert_eq!((partial.instruments, issues), (SoundSet::default().instruments, Vec::new()));
}

#[test]
fn hostile_and_unknown_content_is_clamped_or_dropped_and_listed() {
    let text = r#"{"future":1, "perform":{"curve_step_sec":0, "velocity":900},
        "articulations":{"slide_tap":{"gain":{"mul":2}}, "ghost":{"nope":{"mul":2}, "sustain":{"mul":-3}, "gain":"loud"}},
        "instruments":[
            {"name":"A","parent":"B","tone":{"sustain":1e12,"damping":-4,"brightness":"x"},"strings":{"9":{"low":{"gain":1}}}},
            {"name":"B","parent":"A"}, {"name":"A"}]}"#;
    let (set, issues) = SoundSet::from_json(text).unwrap();
    assert_eq!(set.instruments.len(), 2);
    assert!(set.instruments.iter().filter(|i| i.parent.is_some()).count() == 1, "the cycle is cut");
    assert_eq!(set.instruments[0].tone.0, [("damping".to_owned(), 0.0), ("sustain".to_owned(), 30.0)].into());
    assert_eq!((set.perform_tuning().velocity, set.perform_tuning().curve_step_sec), (127, 0.002));
    assert!(set.instruments[0].strings.is_empty());
    for part in ["future", "slide_tap", "nope", "gain", "velocity", "brightness", "instruments"] {
        assert!(issues.iter().any(|i| i.contains(part)), "{part}: {issues:?}");
    }
    assert!(SoundSet::from_json("[]").is_err() && SoundSet::from_json("{").is_err());
}

#[test]
fn split_articulations_sound_alike_by_default_and_ghost_follows_the_base() {
    let set = SoundSet::default();
    let render = |set: &SoundSet, kind, attack, ghost| {
        let mut n = played(&[(57, 0.0, 0.5)]).remove(0);
        (n.kind, n.attack, n.ghost) = (kind, attack, ghost);
        NoteSynth::render_offline(&[n], set, "Acoustic", RATE, PitchRef::default(), 0.3)
    };
    use fretscribe_core::perform::Attack;
    assert_eq!(render(&set, Articulation::Slap, Attack::Pick, false), render(&set, Articulation::Pop, Attack::Pick, false));
    assert_eq!(render(&set, Articulation::Normal, Attack::Hammer, false), render(&set, Articulation::Normal, Attack::PullOff, false));
    assert_eq!(render(&set, Articulation::Harmonic, Attack::Pick, false), render(&set, Articulation::PinchHarmonic, Attack::Pick, false));
    let mut dull = set.clone();
    dull.set(at(0, Layer::Base, "brightness"), Some(Change::Set(0.05)));
    for kind in [Articulation::Normal, Articulation::Slap] {
        assert_eq!(render(&set, kind, Attack::Pick, true) != render(&dull, kind, Attack::Pick, true), kind == Articulation::Normal, "slap sets its own brightness");
    }
}

#[test]
fn every_new_tone_and_amp_parameter_is_heard_and_stays_finite() {
    let render = |set: &SoundSet| NoteSynth::render_offline(&played(&[(57, 0.0, 0.5)]), set, "Acoustic", RATE, PitchRef::default(), 0.6);
    let reference = render(&SoundSet::default());
    for (id, v) in [("pick_position", 0.2), ("click_level", 3.0), ("stiffness", 0.5), ("pitch_env", 40.0), ("release", 0.3), ("body_low_gain", 9.0), ("body_peak_gain", 9.0)] {
        let mut set = SoundSet::default();
        set.set(at(0, Layer::Base, id), Some(Change::Set(v)));
        let audio = render(&set);
        assert!(audio != reference && audio.iter().all(|s| s.is_finite()) && rms(&audio) > 0.001, "{id}");
    }
    // Every extreme at once neither blows up nor hangs.
    for top in [false, true] {
        let mut set = SoundSet::default();
        for p in &PARAMS[..TONES + AMPS] {
            set.set(at(0, Layer::Base, p.id), Some(Change::Set(if top { p.max } else { p.min })));
        }
        for midi in [24, 108] {
            let audio = NoteSynth::render_offline(&played(&[(midi, 0.0, 0.5)]), &set, "Acoustic", RATE, PitchRef::default(), 0.6);
            assert!(audio.iter().all(|s| s.is_finite() && s.abs() < 1000.0), "{top} {midi}");
        }
    }
}

#[test]
fn a_new_sound_reaches_the_synth_without_freeing_on_its_thread() {
    let mut synth = NoteSynth::new(RATE);
    let old = std::sync::Arc::clone(&synth.sound);
    let new = std::sync::Arc::new(SoundSet::default().resolve());
    let returned = synth.load_sound(new.clone(), 3);
    assert!(std::sync::Arc::ptr_eq(&old, &returned) && std::sync::Arc::ptr_eq(&new, &synth.sound));
    synth.set_instrument("Overdrive");
    let mut custom = SoundSet::default();
    custom.instruments.reverse();
    synth.set_sound(&custom);
    assert_eq!(synth.sound.instruments[synth.instrument].name, "Overdrive");
}
