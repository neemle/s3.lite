//! Go package `internal/event/target`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

mod amqp;
pub use amqp::*;
mod elasticsearch;
pub use elasticsearch::*;
mod kafka;
pub use kafka::*;
// kafka.rs: config surface plus the producer target (pure Rust wire client, kafka/part_03_wire.rs).
mod kafka_scram_client_contrib;
pub use kafka_scram_client_contrib::*;
mod mqtt;
pub use mqtt::*;
mod mysql;
pub use mysql::*;
mod nats;
pub use nats::*;
mod nsq;
pub use nsq::*;
mod postgresql;
pub use postgresql::*;
mod redis;
pub use redis::*;
mod webhook;
pub use webhook::*;
