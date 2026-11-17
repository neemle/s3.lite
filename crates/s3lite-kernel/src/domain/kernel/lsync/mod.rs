//! Go package `internal/lsync`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod lrwmutex;
pub use lrwmutex::*;
