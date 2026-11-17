//! Contract tests of `s3lite-http` through its public API: the HTTP server and listeners (in-process, 127.0.0.1,
//! ephemeral ports), the REST client against fake and real transports, proxy header handling, recorders, deadline
//! connections, the certificate manager and the panic paths of every callback the crate runs.
#![allow(non_snake_case, non_upper_case_globals, dead_code)]

mod certs_tls;
mod common;
mod deadlineconn;
mod fallback;
mod front;
mod handlers;
mod headers;
mod listener_dial;
mod mcontext;
mod panics;
mod panics_callbacks;
mod recorders;
mod rest_client;
mod server;
mod tls_verify;
mod transports;
