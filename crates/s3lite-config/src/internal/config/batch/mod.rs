//! Go package `internal/config/batch`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod batch;
pub use batch::*;
mod help;
pub use help::*;
