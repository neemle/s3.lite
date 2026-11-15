//! Go package `internal/logger/target`. `loggertypes` comes from crate `s3lite-logger`; the sinks live here.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub use s3lite_logger::internal::logger::target::loggertypes;
pub mod console;
pub mod http;
pub mod kafka;
pub mod testlogger;
