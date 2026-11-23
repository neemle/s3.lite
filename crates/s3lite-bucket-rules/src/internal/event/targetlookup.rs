//! The only question the notification configuration asks about the configured targets.
#![warn(unused_must_use)]
use crate::internal::event::targetid::TargetID;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;

/// TargetLookup - answers whether a notification target with the given ID is configured. Implemented by the
/// target list of the notify layer; `Config::Validate` / `ParseConfig` only need this one question.
pub trait TargetLookup {
    /// Exists - checks whether target by target ID exists or not.
    fn exists(&self, id: &TargetID) -> bool;
}

impl<T: TargetLookup + ?Sized> TargetLookup for &T {
    fn exists(&self, id: &TargetID) -> bool {
        (**self).exists(id)
    }
}

impl<T: TargetLookup + ?Sized> TargetLookup for Arc<T> {
    fn exists(&self, id: &TargetID) -> bool {
        (**self).exists(id)
    }
}
