//! Thin adapters over the broker client SDKs of the notification targets (rank R0).
//!
//! Each module is the part of one target that touches the third-party client and nothing else: the trait the target
//! talks to, its implementation for the SDK type, the dial function and the bridge from the async SDK to the blocking
//! target traits. The target logic (configuration, queue store, retries, error classification) lives in `s3lite-notify`
//! and runs against test doubles of these traits; the code here can only run against a real broker or database, so the
//! crate is exempt from the unit coverage gate (`coverage = "exempt"` in `arch/coverage/crate_map.toml`).
//!
//! Every module is behind the cargo feature of its client.
#![warn(unused_must_use)]

#[cfg(feature = "amqp")]
pub mod amqp;
#[cfg(feature = "mqtt")]
pub mod mqtt;
#[cfg(feature = "mysql")]
pub mod mysql;
#[cfg(feature = "nats")]
pub mod nats;
#[cfg(feature = "postgres")]
pub mod postgres;
#[cfg(feature = "redis")]
pub mod redis;
