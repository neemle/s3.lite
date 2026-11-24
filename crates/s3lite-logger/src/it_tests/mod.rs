//! Integration tests of s3lite-logger: public contract only (`crate::internal::{logger, store}`).
//!
//! The logger is process-global state (targets, flags, output writer, hooks), so every test takes the gate of
//! `common::env()` and starts from the documented defaults.
#![expect(clippy::cognitive_complexity, reason = "assertion tables: every assert! macro counts as a branch")]
pub(crate) mod audit;
pub(crate) mod common;
pub(crate) mod console;
pub(crate) mod exit;
pub(crate) mod hooks;
pub(crate) mod log_if;
pub(crate) mod logonce;
pub(crate) mod panics;
pub(crate) mod reqinfo;
pub(crate) mod rotate;
pub(crate) mod stack_trace;
pub(crate) mod store;
pub(crate) mod subsys;
pub(crate) mod targets;
