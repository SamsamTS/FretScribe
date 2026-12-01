//! Shared serde helpers of the project format (`project` and `history`).
//!
//! A value equal to its field's default is not written, and a missing field reads as that default.
//! Those defaults are therefore part of the format: after the first release, changing one changes
//! what old files mean, so it needs a `version` bump. App settings must never feed them.

pub(crate) fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

pub(crate) fn default_true() -> bool {
    true
}

pub(crate) fn is_true(value: &bool) -> bool {
    *value
}
