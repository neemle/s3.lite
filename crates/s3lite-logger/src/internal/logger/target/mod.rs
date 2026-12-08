//! The reference package `internal/logger/target`: only `loggertypes` (the `LogSink` vocabulary) lives in this
//! crate; the sinks themselves (console, http, kafka, testlogger) are in `s3lite-logsink`.
#![warn(unused_must_use)]

pub mod loggertypes;
