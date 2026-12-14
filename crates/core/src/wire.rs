//! Shared serde helpers of the project format (`project` and `history`), and `read_over`, the
//! field-by-field reading of the state and settings files.
//!
//! A value equal to its field's default is not written, and a missing field reads as that default.
//! Those defaults are therefore part of the format: after the first release, changing one changes
//! what old files mean, so it needs a `version` bump. App settings must never feed them.
//!
//! An optional value that cannot be read (such as an enum value added by a later app) is dropped
//! alone and recorded, which makes the load lossy. `deny_unknown_fields` is never used.

use std::cell::Cell;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::model::TrackRole;
use crate::pitch::PitchRef;

thread_local! {
    static DROPPED: Cell<bool> = const { Cell::new(false) };
}

/// Runs a load and says whether any of its lenient values was dropped.
pub(crate) fn tracking<T>(load: impl FnOnce() -> T) -> (T, bool) {
    let before = DROPPED.replace(false);
    let loaded = load();
    (loaded, DROPPED.replace(before))
}

/// Reads `text` as a `T`; `None` when it does not parse or holds any value this version does not recognise.
pub fn strict_from_json<T: DeserializeOwned>(text: &str) -> Option<T> {
    let (loaded, dropped) = tracking(|| serde_json::from_str(text));
    loaded.ok().filter(|_| !dropped)
}

pub(crate) fn record_drop() {
    DROPPED.set(true);
}

fn lenient_or<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D, fallback: fn() -> T) -> Result<T, D::Error> {
    Ok(T::deserialize(Value::deserialize(d)?).unwrap_or_else(|_| {
        record_drop();
        fallback()
    }))
}

pub(crate) fn lenient<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    lenient_or(d, T::default)
}

/// Loses only the items that cannot be read.
pub(crate) fn lenient_list<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error> {
    let items = Vec::<Value>::deserialize(d)?;
    Ok(items.into_iter().filter_map(|v| T::deserialize(v).map_err(|_| record_drop()).ok()).collect())
}

pub(crate) fn lenient_true<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    lenient_or(d, default_true)
}

pub(crate) fn default_reference_hz() -> f32 {
    PitchRef::default().a4_hz()
}

pub(crate) fn is_default_reference_hz(hz: &f32) -> bool {
    *hz == default_reference_hz()
}

pub(crate) fn lenient_reference_hz<'de, D: Deserializer<'de>>(d: D) -> Result<f32, D::Error> {
    lenient_or(d, default_reference_hz)
}

pub(crate) fn lenient_role<'de, D: Deserializer<'de>>(d: D) -> Result<TrackRole, D::Error> {
    lenient_or(d, || TrackRole::Other)
}

pub(crate) fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

pub(crate) fn default_true() -> bool {
    true
}

pub(crate) fn is_true(value: &bool) -> bool {
    *value
}

/// Reads a JSON object over `base`, field by field, for files that must survive any bad value:
/// what cannot be read keeps its value from `base`, objects are merged key by key, and a list
/// loses only the items that cannot be read.
pub fn read_over<T: Serialize + DeserializeOwned>(base: T, file: Map<String, Value>) -> T {
    let Ok(mut accepted) = serde_json::to_value(&base) else { return base };
    for (key, value) in file {
        overlay::<T>(&mut accepted, &mut vec![key], value);
    }
    serde_json::from_value(accepted).unwrap_or(base)
}

fn overlay<T: DeserializeOwned>(accepted: &mut Value, path: &mut Vec<String>, value: Value) {
    let slot = path.iter().try_fold(&*accepted, |v, key| v.get(key));
    match value {
        Value::Object(fields) if slot.is_some_and(Value::is_object) => {
            for (key, value) in fields {
                path.push(key);
                overlay::<T>(accepted, path, value);
                path.pop();
            }
        }
        Value::Array(items) => {
            if !put::<T>(accepted, path, Value::Array(items.clone())) {
                let readable = items.into_iter().filter(|item| put::<T>(&mut accepted.clone(), path, Value::Array(vec![item.clone()])));
                let readable = Value::Array(readable.collect());
                put::<T>(accepted, path, readable);
            }
        }
        value => {
            put::<T>(accepted, path, value);
        }
    }
}

/// Sets the value at `path` if `T` can still be read with it.
fn put<T: DeserializeOwned>(accepted: &mut Value, path: &[String], value: Value) -> bool {
    let mut candidate = accepted.clone();
    let Some((last, parents)) = path.split_last() else { return false };
    let parent = parents.iter().try_fold(&mut candidate, |v, key| v.get_mut(key));
    let Some(Value::Object(parent)) = parent else { return false };
    parent.insert(last.clone(), value);
    let ok = T::deserialize(&candidate).is_ok();
    if ok {
        *accepted = candidate;
    }
    ok
}
