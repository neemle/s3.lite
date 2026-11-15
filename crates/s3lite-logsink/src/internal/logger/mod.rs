//! Go package `internal/logger`, the sink half: `config`, `help`, `legacy`, `targets` (the http/kafka target builders)
//! and `target::{console,http,kafka,testlogger}`. The core of the package (`s3lite-logger`) is glob re-exported, so the
//! moved files keep reaching `crate::internal::logger::LogIf`, `Target`, `Context`, ... under the old paths.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub use s3lite_logger::internal::logger::*;
pub mod target;
mod config;
pub use config::*;
mod help;
pub use help::*;
mod legacy;
pub use legacy::*;
mod targets;
pub use targets::*;
