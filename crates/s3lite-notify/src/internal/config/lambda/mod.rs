//! Go package `internal/config/lambda`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

pub mod event;
pub mod target;
mod config;
pub use config::*;
mod help;
pub use help::*;
mod parse;
pub use parse::*;
