//! Go package `internal/config/heal`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod heal;
pub use heal::*;
mod help;
pub use help::*;
