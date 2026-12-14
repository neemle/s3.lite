//! Integration tests of `s3lite-ldap` through its public contract only (`pkg::ldap`, `pkg::ldapv3`).
//!
//! Everything runs in-process and offline: a fake LDAP server (`fake.rs`: plain, ldaps and StartTLS, an in-memory
//! directory behind it, requests decoded by the independent BER codec of `ber.rs`) and a UDP stub for the DNS SRV
//! lookups. `reference_diff.rs` and `dns_srv.rs` compare against fixtures recorded from the reference libraries.
// Assertion tables count every `assert!` as a branch for the complexity lint; the tests are long on purpose.
#![expect(
    clippy::cognitive_complexity,
    clippy::too_many_lines,
    clippy::excessive_nesting,
    reason = "test tables"
)]

use s3lite_testkit::ldap_server::standard_directory as testdir;
use s3lite_testkit::ldap_server::{ber, fake, tls};

mod codes;
mod dnsstub;

mod config;
mod conn;
mod dn;
mod dns_srv;
mod edges;
mod filter;
mod reference_diff;
mod panics;
