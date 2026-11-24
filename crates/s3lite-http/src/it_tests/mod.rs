//! Contract tests of `s3lite-http` through its public API: the HTTP server and listeners (in-process, 127.0.0.1,
//! ephemeral ports), the REST client against fake and real transports, proxy header handling, recorders, deadline
//! connections, the certificate manager and the panic paths of every callback the crate runs.
#![allow(dead_code)]

pub(crate) mod certs_more;
pub(crate) mod certs_tls;
pub(crate) mod common;
pub(crate) mod fallback;
pub(crate) mod front;
pub(crate) mod gaps_misc;
pub(crate) mod gaps_more;
pub(crate) mod gaps_rest;
pub(crate) mod gaps_server;
pub(crate) mod gaps_tls;
pub(crate) mod handlers;
pub(crate) mod headers;
pub(crate) mod listener_dial;
pub(crate) mod panics;
pub(crate) mod panics_callbacks;
pub(crate) mod recorders;
pub(crate) mod rest_client;
pub(crate) mod rest_more;
pub(crate) mod server;
pub(crate) mod sockets;
pub(crate) mod tls_errors;
pub(crate) mod tls_modes;
pub(crate) mod tls_verify;
pub(crate) mod transports;
