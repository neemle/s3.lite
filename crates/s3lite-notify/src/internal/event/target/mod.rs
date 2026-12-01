//! Go package `internal/event/target`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

pub(crate) mod amqp;
pub use amqp::*;
pub(crate) mod elasticsearch;
pub use elasticsearch::*;
mod format;
pub(crate) use format::*;
pub(crate) mod kafka;
pub use kafka::*;
pub(crate) mod mqtt;
pub use mqtt::*;
pub(crate) mod mysql;
pub use mysql::*;
pub(crate) mod nats;
pub use nats::*;
pub(crate) mod nsq;
pub use nsq::*;
mod outcome;
pub use outcome::*;
pub(crate) mod postgresql;
pub use postgresql::*;
pub(crate) mod redis;
pub use redis::*;
mod webhook;
pub use webhook::*;

#[cfg(all(test, any(feature = "amqp", feature = "kafka", feature = "postgres")))]
#[path = "queue_directory_tests.rs"]
mod test_queue_directory;
