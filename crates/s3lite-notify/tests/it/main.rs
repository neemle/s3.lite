//! Integration tests of s3lite-notify: public contract only (`s3lite_notify::internal::{event, config}`).
//!
//! The environment and the logger registry are process-global, so tests that read configuration take the gate of
//! `common::clean()` first. HTTP-backed tests run on a multi-thread runtime (the targets bridge their async clients
//! with `block_on`).
#![expect(clippy::cognitive_complexity, reason = "assertion tables: every assert! macro counts as a branch")]
mod amqp_addresses;
mod amqp_target;
mod args_validation;
mod common;
mod env_guard;
mod config_errors;
mod config_parse;
mod config_values;
mod disabled_kinds;
mod es_delete;
mod es_target;
mod hostile_wire;
mod legacy_config;
mod lifecycle;
mod kafka_target;
mod mqtt_limits;
mod mqtt_target;
mod mqtt_unacknowledged;
mod mysql_dsn;
mod mysql_target;
mod nats_seed;
mod nats_target;
mod nsq_frames;
mod nsq_target;
mod panics;
mod pg_target;
mod redis_target;
mod reported_failures;
mod shared_outcomes;
mod store_dirs;
mod target_list;
mod webhook_target;
