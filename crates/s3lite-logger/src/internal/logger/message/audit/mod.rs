//! Go package `internal/logger/message/audit`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

mod entry;
pub use entry::*;
