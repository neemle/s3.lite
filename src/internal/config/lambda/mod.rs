//! Go package `internal/config/lambda`. Files are glob re-exported to mimic Go's package-wide namespace.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub mod event;
pub mod target;
mod config;
pub use config::*;
mod help;
pub use help::*;
mod parse;
pub use parse::*;
