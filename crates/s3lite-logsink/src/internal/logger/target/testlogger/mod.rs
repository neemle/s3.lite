//! Go package `internal/logger/target/testlogger`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod testlogger;
pub use testlogger::*;
