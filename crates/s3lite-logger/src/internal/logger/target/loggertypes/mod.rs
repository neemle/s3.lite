//! Go package `internal/logger/target/loggertypes`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod targettype_string;
pub use targettype_string::*;
mod types;
pub use types::*;
