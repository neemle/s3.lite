//! Go package `internal/logger/target/console`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod console;
pub use console::*;
