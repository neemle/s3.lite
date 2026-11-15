//! Go package `internal/logger/target`: only `loggertypes` (the `LogSink` vocabulary) lives in this crate; the sinks
//! themselves (console, http, kafka, testlogger) are in `s3lite-logsink`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

pub mod loggertypes;
