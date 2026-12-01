//! Go package `internal/logger/target`. `loggertypes` comes from crate `s3lite-logger`; the sinks live here.
#![warn(unused_must_use)]

pub use s3lite_logger::internal::logger::target::loggertypes;
pub mod console;
pub mod http;
pub mod kafka;
pub(crate) mod stored;

#[cfg(test)]
#[path = "queue_directory_tests.rs"]
mod queue_directory;
