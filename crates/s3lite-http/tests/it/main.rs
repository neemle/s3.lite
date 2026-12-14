//! Contract tests of `s3lite-http` through its public API: the HTTP server and listeners (in-process, 127.0.0.1,
//! ephemeral ports), the REST client against fake and real transports, proxy header handling, recorders, deadline
//! connections, the certificate manager and the panic paths of every callback the crate runs.
#![allow(dead_code)]

mod accept_error;
mod body_edges;
mod certificate_texts;
mod certs_more;
mod certs_tls;
mod common;
mod fallback;
mod forwarding;
mod front;
mod gaps_misc;
mod gaps_more;
mod gaps_rest;
mod gaps_server;
mod gaps_tls;
mod handlers;
mod headers;
mod listener_dial;
mod panics;
mod panics_callbacks;
mod proxy;
mod proxy_edges;
mod recorders;
mod reload_signal;
mod rest_client;
mod rest_more;
mod server;
mod server_edges;
mod sockets;
mod tls_errors;
mod tls_modes;
mod tls_verify;
mod transport_edges;
mod transports;
mod vrf;
