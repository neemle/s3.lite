//! Go package `internal/config/browser`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod browser;
pub use browser::*;
mod help;
pub use help::*;
