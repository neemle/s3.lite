//! Go package `internal/logger/target/kafka`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

mod kafka;
pub use kafka::*;
mod scram;
mod kafka_scram_client_contrib;
pub use kafka_scram_client_contrib::*;
