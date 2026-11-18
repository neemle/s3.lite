//! Integration tests of `s3lite-idp` through its public contract only (`internal::config::{identity, policy}`).
//!
//! Everything runs in-process and offline: an OpenID provider and the plugin endpoints are served by a tiny HTTP
//! server on 127.0.0.1 (`http.rs`, `idp.rs`); the LDAP identity runs against the fake LDAP server of the
//! `s3lite-ldap` tests, shared here through `#[path]` so there is one copy of the BER codec and the directory.
// Assertion tables count every `assert!` as a branch for the complexity lint; the tests are long on purpose.
#![expect(
    clippy::cognitive_complexity,
    clippy::too_many_lines,
    clippy::excessive_nesting,
    reason = "test tables"
)]
// The shared LDAP helpers define more than these tests use.
#![allow(dead_code)]

#[path = "../../../s3lite-ldap/tests/it/ber.rs"]
mod ber;
#[path = "../../../s3lite-ldap/tests/it/fake.rs"]
mod fake;
#[path = "../../../s3lite-ldap/tests/it/testdir.rs"]
mod testdir;
#[path = "../../../s3lite-ldap/tests/it/tls.rs"]
mod tls;

mod async_http;
mod common;
mod http;
mod idp;

mod jwt_algs;
mod keycloak;
mod ldap;
mod ldap_failures;
mod jwks;
mod openid;
mod openid_failures;
mod panics;
mod plugin_failures;
mod plugins;
mod validate;
