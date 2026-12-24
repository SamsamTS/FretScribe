//! The synth's sound as data. A value is resolved in layers: the `PARAMS` default, then each
//! instrument from the root parent down (tone for all strings, then per string), then for an
//! articulation the sparse changes of `DEFAULT_ARTS`, the set and the instruments. `PARAMS` is the
//! only place to add a parameter; clamping, resolution and the lab follow from it.

use std::collections::BTreeMap;

use fretscribe_core::perform::PerformTuning;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

pub const STRINGS: usize = 8;
/// The fret of a string's `high` tone.
pub const TOP_FRET: u8 = 24;
/// A cutoff at the top of its range leaves the amp's tone filter open.
pub const OPEN_CUTOFF_HZ: f64 = 20_000.0;
const VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Tone,
    Amp,
    Perform,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Mul,
    Add,
    Set,
    Mix,
}

/// What an articulation does to a tone value.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Mul(f64),
    Add(f64),
    Set(f64),
    Mix { to: f64, amount: f64 },
}

impl Change {
    pub fn apply(self, v: f32) -> f32 {
        match self {
            Self::Mul(k) => v * k as f32,
            Self::Add(k) => v + k as f32,
            Self::Set(k) => k as f32,
            Self::Mix { to, amount } => v + (to as f32 - v) * amount as f32,
        }
    }

    pub fn kind(self) -> Kind {
        match self {
            Self::Mul(_) => Kind::Mul,
            Self::Add(_) => Kind::Add,
            Self::Set(_) => Kind::Set,
            Self::Mix { .. } => Kind::Mix,
        }
    }

    /// The change of `kind` that leaves `v` as it is.
    pub fn neutral(kind: Kind, v: f64) -> Self {
        match kind {
            Kind::Mul => Self::Mul(1.0),
            Kind::Add => Self::Add(0.0),
            Kind::Set => Self::Set(v),
            Kind::Mix => Self::Mix { to: v, amount: 0.5 },
        }
    }
}

type Access = (fn(&PerformTuning) -> f64, fn(&mut PerformTuning, f64));

pub struct Param {
    pub id: &'static str,
    pub label: &'static str,
    pub scope: Scope,
    pub unit: &'static str,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub log: bool,
    /// The change an articulation makes by default.
    pub change: Kind,
    /// The `PerformTuning` field of a `Scope::Perform` parameter.
    pub access: Option<Access>,
}

impl Param {
    /// Finite, in range, and rounded to the file's precision.
    pub fn clamp(&self, v: f64) -> f64 {
        let v = if v.is_finite() { v } else { self.default };
        (v.clamp(self.min, self.max) * 1e4).round() / 1e4
    }
}

macro_rules! params {
    (
        $($scope:ident $id:ident $label:literal $unit:literal $min:literal $max:literal $default:literal $log:literal $change:ident;)*
        @perform: $($pid:ident: $ty:ty, $plabel:literal $punit:literal $pmin:literal $pmax:literal;)*
    ) => {
        pub const PARAMS: &[Param] = &[
            $(Param { id: stringify!($id), label: $label, scope: Scope::$scope, unit: $unit, min: $min, max: $max, default: $default, log: $log, change: Kind::$change, access: None },)*
            $(Param { id: stringify!($pid), label: $plabel, scope: Scope::Perform, unit: $punit, min: $pmin, max: $pmax, default: PerformTuning::DEFAULT.$pid as f64, log: false, change: Kind::Set,
                access: Some((|t| t.$pid as f64, |t, v| t.$pid = v as $ty)) },)*
        ];
    };
}

// Tone parameters first, then the amp's: their positions index the resolved tables.
params! {
    Tone sustain          "Sustain (T60)"      "s"     0.01 30.0    2.5    true  Mul;
    Tone damping          "Damping"            ""      0.0  0.5     0.5    false Mix;
    Tone brightness       "Brightness"         ""      0.001 1.0    0.4    true  Mul;
    Tone excitation       "Excitation level"   "rms"   0.01 0.5     0.18   true  Mul;
    Tone gain             "Gain"               "x"     0.0  4.0     1.0    false Mul;
    Tone release          "Release"            "s"     0.002 2.0    0.03   true  Mul;
    Tone pick_position    "Pick position"      ""      0.0  0.5     0.0    false Set;
    Tone click_level      "Attack click"       ""      0.0  12.0    0.0    false Set;
    Tone click_decay      "Click decay"        "s"     0.002 0.2    0.02   true  Mul;
    Tone click_brightness "Click brightness"   ""      0.001 1.0    0.02   true  Mul;
    Tone noise_hit        "Noise instead of string" "" 0.0  1.0     0.0    false Set;
    Tone noise_brightness "Noise brightness"   ""      0.001 1.0    0.35   true  Mul;
    Tone stiffness        "String stiffness"   ""      0.0  0.7     0.0    false Add;
    Tone pitch_env        "Attack pitch"       "cents" -100.0 100.0 0.0    false Add;
    Tone pitch_env_time   "Attack pitch time"  "s"     0.005 0.5    0.04   true  Mul;
    Amp drive             "Drive"              ""      0.0  50.0    0.0    false Set;
    Amp cutoff            "Tone filter (top = open)" "Hz" 200.0 20000.0 20000.0 true Set;
    Amp level             "Level"              "x"     0.0  4.0     1.0    false Set;
    Amp body_low_gain     "Body low shelf"     "dB"    -18.0 18.0   0.0    false Set;
    Amp body_low_freq     "Low shelf freq"     "Hz"    40.0 1000.0  150.0  true  Set;
    Amp body_peak_gain    "Body peak"          "dB"    -18.0 18.0   0.0    false Set;
    Amp body_peak_freq    "Peak freq"          "Hz"    50.0 8000.0  400.0  true  Set;
    Amp body_peak_q       "Peak Q"             ""      0.3  10.0    1.0    true  Set;
    @perform:
    velocity: u8, "Velocity" "" 1.0 127.0;
    soft_velocity: u8, "Hammer / pull velocity" "" 1.0 127.0;
    grace_velocity: u8, "Grace velocity" "" 1.0 127.0;
    dead_velocity: u8, "Dead velocity" "" 1.0 127.0;
    ghost_percent: u8, "Ghost velocity share" "%" 0.0 100.0;
    slap_velocity: u8, "Slap / pop velocity" "" 1.0 127.0;
    min_ramp_sec: f64, "Shortest ramp" "s" 0.005 2.0;
    max_ramp_sec: f64, "Longest ramp" "s" 0.005 4.0;
    curve_step_sec: f64, "Curve step" "s" 0.002 0.1;
    vibrato_hz: f64, "Vibrato rate" "Hz" 0.1 20.0;
    vibrato_cents: f64, "Vibrato depth" "cents" 0.0 200.0;
    vibrato_delay_sec: f64, "Vibrato delay" "s" 0.0 2.0;
    auto_vibrato_min_beats: f64, "Auto vibrato from" "beats" 0.0 16.0;
    auto_vibrato_peak: f64, "Auto vibrato peak" "" 0.01 0.99;
    dead_sec: f64, "Dead length" "s" 0.01 1.0;
    palm_mute_length: f64, "Palm mute length share" "" 0.05 1.0;
    palm_mute_max_sec: f64, "Palm mute max length" "s" 0.02 4.0;
    min_note_sec: f64, "Shortest note" "s" 0.005 0.5;
}

/// The position of `id` in `PARAMS`.
pub const fn param_index(id: &str) -> usize {
    let mut i = 0;
    loop {
        let (a, b) = (PARAMS[i].id.as_bytes(), id.as_bytes());
        let mut k = 0;
        while k < a.len() && k < b.len() && a[k] == b[k] {
            k += 1;
        }
        if k == a.len() && k == b.len() {
            return i;
        }
        i += 1;
    }
}

pub const TONES: usize = param_index("drive");
pub const AMPS: usize = param_index("velocity") - TONES;

macro_rules! arts {
    ($($v:ident $id:literal $label:literal),*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Art { $($v),* }

        impl Art {
            pub const ALL: &[Art] = &[$(Art::$v),*];

            /// The key in a sound set file.
            pub fn id(self) -> &'static str {
                match self { $(Self::$v => $id),* }
            }

            pub fn label(self) -> &'static str {
                match self { $(Self::$v => $label),* }
            }
        }
    };
}

arts!(Normal "normal" "Normal (pick)", HammerOn "hammer_on" "Hammer-on", PullOff "pull_off" "Pull-off", Grace "grace" "Grace", Dead "dead" "Dead",
    PalmMute "palm_mute" "Palm mute", NaturalHarmonic "natural_harmonic" "Natural harmonic", PinchHarmonic "pinch_harmonic" "Pinch harmonic",
    Tap "tap" "Tap", Slap "slap" "Slap", Pop "pop" "Pop", Ghost "ghost" "Ghost");

/// The articulations of every instrument, unless a set or an instrument says otherwise.
#[rustfmt::skip]
pub const DEFAULT_ARTS: &[(Art, &str, Change)] = {
    use Art::*;
    use Change::{Mix, Mul, Set};
    &[
        (HammerOn, "brightness", Mul(0.5)), (HammerOn, "gain", Mul(0.65)),
        (PullOff, "brightness", Mul(0.5)), (PullOff, "gain", Mul(0.65)),
        (Dead, "sustain", Set(0.04)), (Dead, "gain", Mul(1.6)), (Dead, "noise_hit", Set(1.0)),
        (PalmMute, "sustain", Mul(0.15)), (PalmMute, "damping", Mix { to: 0.5, amount: 0.5 }), (PalmMute, "brightness", Mul(0.6)),
        (NaturalHarmonic, "sustain", Mul(0.6)), (NaturalHarmonic, "damping", Mul(0.5)), (NaturalHarmonic, "brightness", Mul(2.2)),
        (PinchHarmonic, "sustain", Mul(0.6)), (PinchHarmonic, "damping", Mul(0.5)), (PinchHarmonic, "brightness", Mul(2.2)),
        (Slap, "sustain", Mul(0.5)), (Slap, "brightness", Set(0.1)), (Slap, "click_level", Set(4.0)),
        (Pop, "sustain", Mul(0.5)), (Pop, "brightness", Set(0.1)), (Pop, "click_level", Set(4.0)),
    ]
};

/// Name, then sustain, damping, brightness, drive, cutoff and level.
#[rustfmt::skip]
pub const DEFAULT_INSTRUMENTS: [(&str, [f64; 6]); 4] = [
    ("Acoustic",       [2.5,  0.5,  0.4,  0.0,  OPEN_CUTOFF_HZ, 1.0]),
    ("Electric clean", [8.0,  0.12, 0.55, 0.0,  5000.0,         0.85]),
    ("Overdrive",      [9.0,  0.15, 0.55, 5.0,  4000.0,         0.25]),
    ("Distortion",     [10.0, 0.18, 0.6,  18.0, 3200.0,         0.16]),
];

pub fn instrument_names() -> [&'static str; 4] {
    DEFAULT_INSTRUMENTS.map(|i| i.0)
}

/// A string-keyed map that drops unreadable entries instead of failing the whole file.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(transparent)]
pub struct Lax<T>(pub BTreeMap<String, T>);

impl<T> Default for Lax<T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for Lax<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let map = BTreeMap::<String, Value>::deserialize(d)?;
        Ok(Self(map.into_iter().filter_map(|(k, v)| Some((k, T::deserialize(v).ok()?))).collect()))
    }
}

impl<T> std::ops::Deref for Lax<T> {
    type Target = BTreeMap<String, T>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<T> std::ops::DerefMut for Lax<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

pub type Values = Lax<f64>;
/// Per articulation id, per parameter id.
pub type Arts = Lax<Lax<Change>>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StringTone {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub low: Values,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub high: Values,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Instrument {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub tone: Values,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub amp: Values,
    /// Keyed by the string's index from the lowest.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub strings: Lax<StringTone>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub articulations: Arts,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SoundSet {
    pub version: u32,
    pub name: String,
    pub note: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub perform: Values,
    /// Over `DEFAULT_ARTS`, for every instrument.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub articulations: Arts,
    pub instruments: Vec<Instrument>,
}

impl Default for SoundSet {
    fn default() -> Self {
        let instruments = DEFAULT_INSTRUMENTS
            .iter()
            .map(|&(name, v)| {
                let mut i = Instrument { name: name.to_owned(), ..Instrument::default() };
                for (id, v) in ["sustain", "damping", "brightness", "drive", "cutoff", "level"].into_iter().zip(v) {
                    let p = &PARAMS[param_index(id)];
                    if v != p.default {
                        if p.scope == Scope::Amp { &mut i.amp } else { &mut i.tone }.insert(id.to_owned(), v);
                    }
                }
                i
            })
            .collect();
        Self { version: VERSION, name: String::new(), note: String::new(), perform: Lax::default(), articulations: Lax::default(), instruments }
    }
}

/// Where in an instrument a parameter is set. The amp's parameters live in `Base`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    /// All strings.
    Base,
    Low(u8),
    High(u8),
    Art(Art),
}

/// A place a value can be set. `inst` is `None` for what is shared (articulations) or global (performance).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Addr {
    pub inst: Option<usize>,
    pub layer: Layer,
    pub param: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The `PARAMS` default or `DEFAULT_ARTS`.
    Default,
    /// The articulations shared by every instrument.
    Shared,
    /// Instrument `.0`, at this layer; a string layer may name a neighbouring string.
    At(usize, Layer),
}

impl SoundSet {
    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.instruments.iter().position(|i| i.name == name)
    }

    /// The instrument's ancestors and itself, root first; a cycle is cut.
    pub fn chain(&self, inst: usize) -> Vec<usize> {
        let mut chain = vec![inst];
        while let Some(parent) = chain.last().and_then(|&i| self.instruments[i].parent.as_deref()).and_then(|p| self.index_of(p)) {
            if chain.contains(&parent) {
                break;
            }
            chain.push(parent);
        }
        chain.reverse();
        chain
    }

    /// What is set at exactly this address; plain values read as `Change::Set`.
    pub fn get(&self, a: Addr) -> Option<Change> {
        let p = &PARAMS[a.param];
        let value = |m: &Values| m.get(p.id).map(|&v| Change::Set(v));
        if p.scope == Scope::Perform {
            return value(&self.perform);
        }
        let Some(inst) = a.inst else {
            let Layer::Art(art) = a.layer else { return None };
            return self.articulations.get(art.id())?.get(p.id).copied();
        };
        let i = self.instruments.get(inst)?;
        match a.layer {
            Layer::Base if p.scope == Scope::Amp => value(&i.amp),
            Layer::Base => value(&i.tone),
            Layer::Low(s) => value(&i.strings.get(&s.to_string())?.low),
            Layer::High(s) => value(&i.strings.get(&s.to_string())?.high),
            Layer::Art(art) => i.articulations.get(art.id())?.get(p.id).copied(),
        }
    }

    /// Sets (clamped) or clears. A plain value takes `Change::Set`'s number, whatever the kind.
    pub fn set(&mut self, a: Addr, change: Option<Change>) {
        let p = &PARAMS[a.param];
        let id = p.id.to_owned();
        let number = change.map(|c| match c {
            Change::Mul(v) | Change::Add(v) | Change::Set(v) | Change::Mix { to: v, .. } => p.clamp(v),
        });
        let put = |m: &mut Values| match number {
            Some(v) => drop(m.insert(id.clone(), v)),
            None => drop(m.remove(&id)),
        };
        if p.scope == Scope::Perform {
            return put(&mut self.perform);
        }
        let put_art = |arts: &mut Arts, art: Art| {
            let entry = arts.entry(art.id().to_owned()).or_default();
            match change {
                Some(c) => drop(entry.insert(id.clone(), clean_change(p, c))),
                None => drop(entry.remove(&id)),
            }
            if entry.is_empty() {
                arts.remove(art.id());
            }
        };
        let Some(inst) = a.inst else {
            if let Layer::Art(art) = a.layer {
                put_art(&mut self.articulations, art);
            }
            return;
        };
        let Some(i) = self.instruments.get_mut(inst) else { return };
        match a.layer {
            Layer::Base if p.scope == Scope::Amp => put(&mut i.amp),
            Layer::Base => put(&mut i.tone),
            Layer::Low(s) | Layer::High(s) => {
                let key = s.to_string();
                let tone = i.strings.entry(key.clone()).or_default();
                put(if matches!(a.layer, Layer::Low(_)) { &mut tone.low } else { &mut tone.high });
                if *tone == StringTone::default() {
                    i.strings.remove(&key);
                }
            }
            Layer::Art(art) => put_art(&mut i.articulations, art),
        }
    }

    /// The value of a tone, amp or performance parameter as heard at this layer (an articulation
    /// layer is not a value: see `change`), and where it comes from.
    pub fn value(&self, a: Addr) -> (f64, Source) {
        let p = &PARAMS[a.param];
        let mut found = (p.default, Source::Default);
        let mut take = |addr: Addr| {
            if let Some(Change::Set(v)) = self.get(addr) {
                found = (v, addr.inst.map_or(Source::Shared, |i| Source::At(i, addr.layer)));
            }
        };
        let Some(inst) = a.inst.filter(|_| p.scope != Scope::Perform) else {
            take(a);
            return found;
        };
        for i in self.chain(inst) {
            take(Addr { inst: Some(i), layer: Layer::Base, ..a });
            let (make, string): (fn(u8) -> Layer, u8) = match a.layer {
                Layer::Low(s) => (Layer::Low, s),
                Layer::High(s) => (Layer::High, s),
                Layer::Base | Layer::Art(_) => continue,
            };
            // The nearest string that sets it, the lower one on a tie.
            let nearest = (0..STRINGS as u8).filter(|&s| self.get(Addr { inst: Some(i), layer: make(s), ..a }).is_some()).min_by_key(|&s| (s.abs_diff(string), s));
            if let Some(s) = nearest {
                take(Addr { inst: Some(i), layer: make(s), ..a });
            }
        }
        found
    }

    /// The change in effect for an articulation of an instrument (`None`: as shared).
    pub fn change(&self, inst: Option<usize>, art: Art, param: usize) -> Option<(Change, Source)> {
        let layer = Layer::Art(art);
        let mut found = DEFAULT_ARTS.iter().find(|d| d.0 == art && d.1 == PARAMS[param].id).map(|d| (d.2, Source::Default));
        if let Some(c) = self.get(Addr { inst: None, layer, param }) {
            found = Some((c, Source::Shared));
        }
        for i in inst.map(|i| self.chain(i)).unwrap_or_default() {
            if let Some(c) = self.get(Addr { inst: Some(i), layer, param }) {
                found = Some((c, Source::At(i, layer)));
            }
        }
        found
    }

    pub fn perform_tuning(&self) -> PerformTuning {
        let mut t = PerformTuning::DEFAULT;
        for p in PARAMS {
            if let (Some((_, set)), Some(&v)) = (p.access, self.perform.get(p.id)) {
                set(&mut t, p.clamp(v));
            }
        }
        t
    }

    /// Flat tables for the synth, all inheritance applied.
    pub fn resolve(&self) -> Resolved {
        let fallback;
        let set = if self.instruments.is_empty() {
            fallback = Self::default();
            &fallback
        } else {
            self
        };
        let instruments = (0..set.instruments.len())
            .map(|i| {
                let value = |layer, param: usize| PARAMS[param].clamp(set.value(Addr { inst: Some(i), layer, param }).0) as f32;
                Voicing {
                    name: set.instruments[i].name.clone(),
                    tones: std::array::from_fn(|s| [Layer::Low(s as u8), Layer::High(s as u8)].map(|layer| std::array::from_fn(|p| value(layer, p)))),
                    arts: Art::ALL.iter().map(|&art| std::array::from_fn(|p| set.change(Some(i), art, p).map(|c| c.0))).collect(),
                    amp: std::array::from_fn(|p| value(Layer::Base, TONES + p)),
                }
            })
            .collect();
        Resolved { instruments }
    }

    /// Adds the instrument, or changes its parent. With `with` and `without_instrument`, what the
    /// lab's "Copy as Rust" writes.
    pub fn with_instrument(mut self, name: &str, parent: Option<&str>) -> Self {
        let parent = parent.map(str::to_owned);
        match self.index_of(name) {
            Some(i) => self.instruments[i].parent = parent,
            None => self.instruments.push(Instrument { name: name.to_owned(), parent, ..Instrument::default() }),
        }
        self
    }

    pub fn without_instrument(mut self, name: &str) -> Self {
        self.instruments.retain(|i| i.name != name);
        self
    }

    /// `set` by instrument name and parameter id; unknown ones are ignored.
    pub fn with(mut self, inst: Option<&str>, layer: Layer, id: &str, change: Option<Change>) -> Self {
        let param = PARAMS.iter().position(|p| p.id == id);
        let inst = inst.map(|n| self.index_of(n));
        if let (Some(param), false) = (param, inst == Some(None)) {
            self.set(Addr { inst: inst.flatten(), layer, param }, change);
        }
        self
    }

    /// Clamps every value and drops what is unknown or impossible.
    pub fn sanitize(&mut self) {
        fn values(m: &mut Values, scope: Scope) {
            m.retain(|id, v| {
                let p = PARAMS.iter().find(|p| p.id == id && p.scope == scope);
                p.inspect(|p| *v = p.clamp(*v)).is_some()
            });
        }
        fn arts(a: &mut Arts) {
            a.retain(|art, changes| {
                changes.retain(|id, c| {
                    let p = PARAMS.iter().find(|p| p.id == id && p.scope == Scope::Tone);
                    p.inspect(|p| *c = clean_change(p, *c)).is_some()
                });
                Art::ALL.iter().any(|a| a.id() == art) && !changes.is_empty()
            });
        }
        self.version = VERSION;
        values(&mut self.perform, Scope::Perform);
        arts(&mut self.articulations);
        let mut names = Vec::<String>::new();
        self.instruments.retain(|i| {
            let new = !i.name.is_empty() && !names.contains(&i.name);
            names.push(i.name.clone());
            new
        });
        if self.instruments.is_empty() {
            self.instruments = Self::default().instruments;
        }
        for i in &mut self.instruments {
            values(&mut i.tone, Scope::Tone);
            values(&mut i.amp, Scope::Amp);
            arts(&mut i.articulations);
            i.strings.retain(|k, s| {
                values(&mut s.low, Scope::Tone);
                values(&mut s.high, Scope::Tone);
                k.parse::<usize>().is_ok_and(|n| n < STRINGS && n.to_string() == *k) && *s != StringTone::default()
            });
        }
        for i in 0..self.instruments.len() {
            // A parent that is unknown or leads back here is rejected.
            let mut seen = vec![i];
            let mut at = i;
            while let Some(name) = self.instruments[at].parent.clone() {
                match self.index_of(&name) {
                    Some(p) if !seen.contains(&p) => {
                        seen.push(p);
                        at = p;
                    }
                    _ => {
                        self.instruments[at].parent = None;
                        break;
                    }
                }
            }
        }
    }

    /// Loads what it can; the second value lists what was ignored or changed.
    pub fn from_json(text: &str) -> Result<(Self, Vec<String>), String> {
        let raw: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if !raw.is_object() {
            return Err("not a sound set".to_owned());
        }
        let mut set = Self::deserialize(&raw).map_err(|e| e.to_string())?;
        set.sanitize();
        let mut issues = Vec::new();
        differences(&raw, &serde_json::to_value(&set).map_err(|e| e.to_string())?, "", &mut issues);
        Ok((set, issues))
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

fn clean_change(p: &Param, c: Change) -> Change {
    // Factors and offsets have their own bounds: the result is clamped when applied.
    let bound = |v: f64, neutral: f64| if v.is_finite() { (v.clamp(-1e5, 1e5) * 1e4).round() / 1e4 } else { neutral };
    match c {
        Change::Mul(v) => Change::Mul(bound(v, 1.0).max(0.0)),
        Change::Add(v) => Change::Add(bound(v, 0.0)),
        Change::Set(v) => Change::Set(p.clamp(v)),
        Change::Mix { to, amount } => Change::Mix { to: p.clamp(to), amount: bound(amount, 0.0).clamp(0.0, 1.0) },
    }
}

/// What `raw` says that `kept` does not.
fn differences(raw: &Value, kept: &Value, path: &str, out: &mut Vec<String>) {
    let empty = |v: &Value| v.is_null() || v.as_object().is_some_and(|m| m.is_empty()) || v.as_str() == Some("");
    match (raw, kept) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, v) in a {
                let path = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
                match b.get(k) {
                    Some(w) => differences(v, w, &path, out),
                    None if !empty(v) => out.push(format!("ignored {path}")),
                    None => {}
                }
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => a.iter().zip(b).enumerate().for_each(|(i, (v, w))| differences(v, w, &format!("{path}[{i}]"), out)),
        (Value::Number(a), Value::Number(b)) if a.as_f64().zip(b.as_f64()).is_some_and(|(a, b)| (a - b).abs() < 1e-3) => {}
        _ if raw == kept => {}
        _ => out.push(format!("changed {path}: {raw} to {kept}")),
    }
}

pub type Tone = [f32; TONES];

/// One instrument, ready for the audio thread.
#[derive(Clone, Debug)]
pub struct Voicing {
    pub name: String,
    tones: [[Tone; 2]; STRINGS],
    arts: Vec<[Option<Change>; TONES]>,
    pub amp: [f32; AMPS],
}

impl Voicing {
    /// The tone at a fret of a string, between its two sets, then the articulations in order.
    pub fn tone(&self, string: u8, fret: u8, arts: impl IntoIterator<Item = Art>) -> Tone {
        let [low, high] = &self.tones[usize::from(string).min(STRINGS - 1)];
        let x = f32::from(fret.min(TOP_FRET)) / f32::from(TOP_FRET);
        let mut tone: Tone = std::array::from_fn(|p| {
            let (a, b) = (low[p], high[p]);
            if a == b {
                a
            } else if PARAMS[p].log && a > 0.0 && b > 0.0 {
                a * (b / a).powf(x)
            } else {
                a + (b - a) * x
            }
        });
        for art in arts {
            for (p, (v, change)) in tone.iter_mut().zip(&self.arts[art as usize]).enumerate() {
                if let Some(c) = change {
                    *v = c.apply(*v).clamp(PARAMS[p].min as f32, PARAMS[p].max as f32);
                }
            }
        }
        tone
    }
}

#[derive(Clone, Debug)]
pub struct Resolved {
    pub instruments: Vec<Voicing>,
}

impl Default for Resolved {
    fn default() -> Self {
        SoundSet::default().resolve()
    }
}

impl Resolved {
    /// Unknown names are the first instrument.
    pub fn index_of(&self, name: &str) -> usize {
        self.instruments.iter().position(|i| i.name == name).unwrap_or(0)
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/audio/sound.rs"]
mod tests;
