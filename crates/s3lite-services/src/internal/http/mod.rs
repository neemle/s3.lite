//! Go package `internal/http`. The plumbing (server, listeners, transports, TLS, recorder statistics, header names) lives
//! in crate `s3lite-http`; this facade re-exports it under the old path and adds the `legacy` bridge: the pieces of the
//! old router that still speak the Go `net/http` shim (`ResponseWriter`, the response recorder, `UseHandler`,
//! `alias_request_headers` over a shim header). The bridge dies with the old router.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

mod legacy;

/// The final handler of the old router (a `net/http` shim handler); the app installs it with `UseHandler`.
pub type LegacyHandler = crate::vendor::net_http::Handler;

pub use s3lite_http::internal::http::*;

pub use legacy::{
    Flush, Flusher, Hijacker, NewResponseRecorder, ReaderFrom, RecorderError, ResponseRecorder, ResponseWriter, ServerLegacyExt,
    alias_request_headers,
};
