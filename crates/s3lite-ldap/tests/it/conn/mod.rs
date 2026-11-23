//! `go_ldap::Conn` against the fake server: dialing, simple bind, search, paging, controls, StartTLS, ldaps,
//! timeouts and what a misbehaving server can do to the client.

mod constants;
mod controls_are;
mod connection_dial;
mod tls_start;
mod opaque;

use constants::{T5};
use controls_are::{assert_protocol_error, attribute, bind_error_for, closed_port, code_of, dial, msg, scripted, search_all};
use opaque::{Opaque};
