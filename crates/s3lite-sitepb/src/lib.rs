//! The site-to-site RPC of site replication.
//!
//! * [`pb`]: the messages, client and server of `proto/site.proto` (gRPC over HTTP/2, via tonic and prost).
//! * [`token`], [`verify`] and [`Signed`]: the request token every call carries and the channel wrapper that signs calls.
//! * [`SiteBackend`] and [`routes`]: the server side; a backend implements the calls, the service checks the token first.
//! * [`dial`] and [`over`]: the client side, a typed client over a signed channel.
#![warn(unused_must_use)]

/// The generated messages, client and server.
#[allow(clippy::all, clippy::too_many_lines, clippy::cognitive_complexity, clippy::excessive_nesting, clippy::too_many_arguments, missing_docs)]
pub mod pb {
    tonic::include_proto!("s3lite.site.v1");
}

mod auth;
mod backend;
mod client;
mod service;

pub use auth::{KEY_HEADER, MAX_SKEW, Signed, TIME_HEADER, TOKEN_HEADER, now_nanos, skew_ok, token, verify};
pub use backend::{Perm, SiteBackend};
pub use client::{Rpc, Stream, dial, over};
pub use service::{SERVICE_PREFIX, routes};

#[cfg(test)]
mod backend_fixture_tests;
