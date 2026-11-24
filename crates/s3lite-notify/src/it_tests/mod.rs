//! Integration tests of s3lite-notify: public contract only (`crate::internal::{event, config}`).
//!
//! The environment and the logger registry are process-global, so tests that read configuration take the gate of
//! `common::clean()` first. HTTP-backed tests run on a multi-thread runtime (the targets bridge their async clients
//! with `block_on`).
#![expect(clippy::cognitive_complexity, reason = "assertion tables: every assert! macro counts as a branch")]
pub(crate) mod amqp_target;
pub(crate) mod args_validation;
pub(crate) mod common;
pub(crate) mod env_guard;
pub(crate) mod config_errors;
pub(crate) mod config_parse;
pub(crate) mod disabled_kinds;
pub(crate) mod es_target;
pub(crate) mod hostile_wire;
pub(crate) mod legacy_config;
pub(crate) mod kafka_target;
pub(crate) mod mqtt_target;
pub(crate) mod mysql_target;
pub(crate) mod nats_target;
pub(crate) mod nsq_target;
pub(crate) mod panics;
pub(crate) mod pg_target;
pub(crate) mod redis_target;
pub(crate) mod reported_failures;
pub(crate) mod shared_outcomes;
pub(crate) mod target_list;
pub(crate) mod webhook_target;
