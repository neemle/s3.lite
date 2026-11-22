//! Go package `internal/event/target`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

mod amqp;
pub use amqp::*;
mod elasticsearch;
pub use elasticsearch::*;
mod format;
pub(crate) use format::*;
mod kafka;
pub use kafka::*;
mod mqtt;
pub use mqtt::*;
mod mysql;
pub use mysql::*;
mod nats;
pub use nats::*;
mod nsq;
pub use nsq::*;
mod outcome;
pub use outcome::*;
mod postgresql;
pub use postgresql::*;
mod redis;
pub use redis::*;
mod webhook;
pub use webhook::*;
