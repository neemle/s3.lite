//! Go package `internal/config/drive`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod drive;
pub use drive::*;
mod help;
pub use help::*;
