//! Go package `internal/handlers`. Source-address trust and reverse proxying live in crate `s3lite-http` (on an
//! `http::HeaderMap` and the peer facts); this facade re-exports them under the old path.
#![allow(unused, dead_code)] #![warn(unused_must_use)]

pub use s3lite_http::internal::handlers::*;
