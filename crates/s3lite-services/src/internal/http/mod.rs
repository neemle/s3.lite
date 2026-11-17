//! Go package `internal/http`. The plumbing (server, listeners, transports, TLS, recorder statistics, header names) lives
//! in crate `s3lite-http`; this facade re-exports it under the old path.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

pub use s3lite_http::internal::http::*;

