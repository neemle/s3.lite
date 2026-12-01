//! Go package `internal/logger`. Files are glob re-exported to mimic Go's package-wide namespace.
#![warn(unused_must_use)]

pub mod message;
pub mod target;
pub mod audit;
pub use audit::*;
mod console;
pub use console::*;
mod hooks;
pub use hooks::*;
mod logger;
pub use logger::*;
mod logonce;
pub use logonce::*;
mod logrotate;
pub use logrotate::*;
mod reqinfo;
pub use reqinfo::*;
mod stack_trace;
pub use stack_trace::*;
mod subsys;
pub use subsys::*;
mod targets;
pub use targets::*;
mod utils;
pub use utils::*;

#[cfg(test)]
static TEST_LOGGER_GLOBALS: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

#[cfg(test)]
mod outputs_tests;
