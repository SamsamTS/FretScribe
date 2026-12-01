//! Shared serde helpers of the project format (`project` and `history`).
//!
//! A value equal to its field's default is not written, and a missing field reads as that default.
//! Those defaults are therefore part of the format: after the first release, changing one changes
//! what old files mean, so it needs a `version` bump. App settings must never feed them.
//!
//! An optional value that cannot be read (such as an enum value added by a later app) is dropped
//! alone and recorded, which makes the load lossy. `deny_unknown_fields` is never used.

use std::cell::Cell;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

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
