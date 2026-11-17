//! Go package `internal/logger/target/kafka`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod kafka;
pub use kafka::*;
mod kafka_settings;
pub use kafka_settings::*;
