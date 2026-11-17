//! Go package `internal/amztime`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod iso8601_time;
pub use iso8601_time::*;
mod parse;
pub use parse::*;
