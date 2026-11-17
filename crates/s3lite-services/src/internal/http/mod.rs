//! Go package `internal/http`. The plumbing (server, listeners, transports, TLS, recorder statistics, header names) lives
//! in crate `s3lite-http`; this facade re-exports it under the old path and adds `legacy`: what the S3 pipeline helpers
//! still use of the Go `net/http` shim (`ResponseWriter`, `alias_request_headers` over a shim header).
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod legacy;

pub use s3lite_http::internal::http::*;

pub use legacy::{Flush, Flusher, Hijacker, ResponseWriter, alias_request_headers};
