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

mod ber;
mod codes;
mod dnsstub;
mod fake;
mod testdir;
mod tls;

mod config;
mod conn;
mod dn;
mod dns_srv;
mod filter;
mod go_diff;
mod panics;
