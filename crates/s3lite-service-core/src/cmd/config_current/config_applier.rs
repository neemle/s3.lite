//! ConfigApplier: the single writer of the reloadable configuration groups (AppState design: `applyDynamicConfig`).
//!
//! Every function that used to write the global config statics (and the worker/scanner/ILM knobs a reload also turns) now lives on
//! [`ConfigApplier`], which holds the state it writes. The process uses [`ConfigApplier::global`]; a test builds its own
//! `AppState`, applies a configuration and asserts that only that state changed.
#![warn(unused_must_use)]








use super::super::*;
use crate::prelude::*;
use super::*;
#[cfg(test)]
#[path = "config_applier_tests.rs"]
mod config_applier_tests;
