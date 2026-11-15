//! Integration tests of s3lite-logsink: public contract only (`s3lite_logsink::internal::logger`).
//!
//! The logger registry, the environment and the HTTP hooks are process-global, so tests take the gate of
//! `common::env()` first.
#![allow(clippy::cognitive_complexity)] // assertion tables: every assert! macro counts as a branch
mod common;
mod config_lookup;
mod console_target;
mod help_legacy;
mod http_target;
mod kafka_target;
mod panics;
mod updates;
