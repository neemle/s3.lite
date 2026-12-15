//! Integration tests of s3lite-logger: public contract only (`s3lite_logger::internal::{logger, store}`).
//!
//! The logger is process-global state (targets, flags, output writer, hooks), so every test takes the gate of
//! `common::env()` and starts from the documented defaults.
#![expect(clippy::cognitive_complexity, reason = "assertion tables: every assert! macro counts as a branch")]
mod anonymous_objects;
mod audit;
mod common;
mod console;
mod exit;
mod hooks;
mod log_if;
mod logonce;
mod panics;
mod reqinfo;
mod rotate;
mod stack_trace;
mod store;
mod subsys;
mod targets;
