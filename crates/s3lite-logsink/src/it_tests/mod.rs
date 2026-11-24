//! Integration tests of s3lite-logsink: public contract only (`crate::internal::logger`).
//!
//! The logger registry, the environment and the HTTP hooks are process-global, so tests take the gate of
//! `common::env()` first.
pub(crate) mod common;
pub(crate) mod config_lookup;
pub(crate) mod console_target;
pub(crate) mod help_legacy;
pub(crate) mod http_faults;
pub(crate) mod http_target;
pub(crate) mod kafka_broker;
pub(crate) mod kafka_target;
pub(crate) mod panics;
pub(crate) mod updates;
