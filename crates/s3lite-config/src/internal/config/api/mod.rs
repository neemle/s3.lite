//! Go package `internal/config/api`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod api;
pub use api::*;
mod help;
pub use help::*;
