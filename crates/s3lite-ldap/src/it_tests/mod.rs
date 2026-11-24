//! Integration tests of `s3lite-ldap` through its public contract only (`pkg::ldap`, `pkg::go_ldap`).
//!
//! Everything runs in-process and offline: a fake LDAP server (`fake.rs`: plain, ldaps and StartTLS, an in-memory
//! directory behind it, requests decoded by the independent BER codec of `ber.rs`) and a UDP stub for the DNS SRV
//! lookups. `go_diff.rs` and `dns_srv.rs` compare against fixtures recorded from the real Go libraries.
// Assertion tables count every `assert!` as a branch for the complexity lint; the tests are long on purpose.
#![expect(
    clippy::cognitive_complexity,
    clippy::too_many_lines,
    clippy::excessive_nesting,
    reason = "test tables"
)]

use s3lite_testkit::ldap_server::standard_directory as testdir;
use s3lite_testkit::ldap_server::{ber, fake, tls};

pub(crate) mod codes;
pub(crate) mod dnsstub;

pub(crate) mod config;
pub(crate) mod conn;
pub(crate) mod dn;
pub(crate) mod dns_srv;
pub(crate) mod filter;
pub(crate) mod go_diff;
pub(crate) mod panics;
