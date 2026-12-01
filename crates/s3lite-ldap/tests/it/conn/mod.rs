//! `go_ldap::Conn` against the fake server: dialing, simple bind, search, paging, controls, StartTLS, ldaps,
//! timeouts and what a misbehaving server can do to the client.

mod constants;
mod controls_are;
mod connection_dial;
mod dial_url_tests;
mod tls_start;
mod opaque;

