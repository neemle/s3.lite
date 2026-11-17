//! Go package `internal/config/callhome`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod callhome;
pub use callhome::*;
mod help;
pub use help::*;
