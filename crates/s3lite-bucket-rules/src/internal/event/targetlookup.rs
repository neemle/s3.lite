//! The only question the notification configuration asks about the configured targets.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

/// TargetLookup - answers whether a notification target with the given ID is configured. Implemented by the
/// target list of the notify layer; `Config::Validate` / `ParseConfig` only need this one question.
pub trait TargetLookup {
    /// Exists - checks whether target by target ID exists or not.
    fn Exists(&self, id: &TargetID) -> bool;
}

impl<T: TargetLookup + ?Sized> TargetLookup for &T {
    fn Exists(&self, id: &TargetID) -> bool {
        (**self).Exists(id)
    }
}

impl<T: TargetLookup + ?Sized> TargetLookup for Arc<T> {
    fn Exists(&self, id: &TargetID) -> bool {
        (**self).Exists(id)
    }
}
