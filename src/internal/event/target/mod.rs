//! Go package `internal/event/target`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]

mod amqp;
pub use amqp::*;
mod elasticsearch;
pub use elasticsearch::*;
mod kafka;
pub use kafka::*;
// kafka.rs always compiles (config surface); its rdkafka-backed target is gated by feature "kafka" inside.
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
