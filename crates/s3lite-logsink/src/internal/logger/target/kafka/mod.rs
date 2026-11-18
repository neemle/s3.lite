//! Go package `internal/logger/target/kafka`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

mod kafka;
pub use kafka::*;
