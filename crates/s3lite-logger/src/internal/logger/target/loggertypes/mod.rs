//! Go package `internal/logger/target/loggertypes`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

mod targettype_string;
pub use targettype_string::*;
mod types;
pub use types::*;
