//! Integration tests of s3lite-notify: public contract only (`s3lite_notify::internal::{event, config}`).
//!
//! The environment and the logger registry are process-global, so tests that read configuration take the gate of
//! `common::clean()` first. HTTP-backed tests run on a multi-thread runtime (the targets bridge their async clients
//! with `block_on`).
#![expect(clippy::cognitive_complexity, reason = "assertion tables: every assert! macro counts as a branch")]
mod args_validation;
mod common;
mod config_parse;
mod disabled_kinds;
mod hostile_wire;
mod panics;
mod target_list;
mod webhook_target;
