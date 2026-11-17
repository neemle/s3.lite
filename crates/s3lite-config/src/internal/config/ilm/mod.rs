//! Go package `internal/config/ilm`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod help;
pub use help::*;
mod ilm;
pub use ilm::*;
