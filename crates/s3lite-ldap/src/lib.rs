//! s3lite-ldap: the LDAP client and the LDAP identity-provider configuration of s3.lite. Rank R2: the crate depends
//! on `s3lite-kernel` (host/port helpers) and on no other s3lite crate.
//!
//! The wire protocol is LDAPv3 (RFC 4511) over TCP, ldaps and StartTLS, implemented with a hand-written BER codec (no `ldap3`
//! dependency): **simple bind, search with the Simple Paged Results control (RFC 2696), StartTLS (RFC 4511 4.14), unbind**. DN
//! strings follow RFC 4514, search filters RFC 4515; the DN parser, the filter compiler and the escaping functions are pinned
//! against the reference libraries by the fixtures of `tests/fixtures/reference_pkgdiff` (ldap v3 / pkg v3.16.1) and
//! `tests/fixtures/reference_dnssrv`. Names keep their reference spelling; errors are `anyhow::Error`.
//!
//! # Public contract
//!
//! Downstream crates import exactly these two modules (the application crate `s3lite-services` re-exports them as `pkg::ldap` and
//! `pkg::ldapv3`):
//!
//! | Module | Items |
//! |---|---|
//! | [`pkg::ldapv3`] | the client: [`Conn`](pkg::ldapv3::Conn) (`Bind`, `UnauthenticatedBind`, `Search`, `SearchWithPaging`, `StartTLS`, `SetTimeout`, `Close`, `IsClosing`), `DialURL` / `Dial` / `DialTLS` with [`DialOpt`](pkg::ldapv3::DialOpt) (`TLSConfig`, `InsecureSkipVerify`, `Timeout`); requests and results: `SearchRequest`, `SearchResult`, `Entry`, `EntryAttribute`, `Control` / `ControlString`, the `Scope*` / `*DerefAliases` constants; DNs: `ParseDN` -> [`DN`](pkg::ldapv3::DN) / `RelativeDN` / `AttributeTypeAndValue` (`Equal`, `EqualFold`, `AncestorOf`, `AncestorOfFold`, `String`), `EscapeDN`, `EscapeFilter`, `CompileFilter` (string filter to BER); errors: `Error` inside `anyhow::Error` (`GetLDAPError`, `IsErrorWithCode`, `IsErrorAnyOf`, `NewError`, the `LDAPResult*` / `Error*` codes, `LDAPResultCodeMap`) |
//! | [`pkg::ldap`] | everything of `ldapv3` (re-exported, callers reach it through here) plus the configuration layer: [`Config`](pkg::ldap::Config) (`Connect`, `LookupBind`, `LookupUsername`, `SearchForUserGroups`, `Validate`, `ValidateOffline`, `ValidateLookup`, the `Get*` accessors of the computed lists), `TlsConfig` (`ToRustls`), `Validation` / `ResultKind` (`ConfigOk`, `ConnectivityError`, ...), `UserLookupResult`, `DNSearchResult`, `BaseDNInfo`, `NormalizeDN`, `DecodeDN`, `LookupDN`, and [`dns_srv`](pkg::ldap::dns_srv) (`LookupSRV`, `LookupSRVWith`, `DnsConf`, `SRV`, `DNSError`) |
//!
//! # Behaviour worth knowing
//!
//! * **Connection modes** of `Config::Connect`: plain text only with `ServerInsecure` (and without
//!   `ServerStartTLS`); `ServerStartTLS` upgrades a plain connection and wins over `ServerInsecure`; otherwise ldaps.
//!   The TLS server name is always the host that is dialed (for SRV targets without their root dot);
//!   `TlsConfig::InsecureSkipVerify` switches certificate verification off. No port in `ServerAddr` means 636.
//!   With `SRVRecordName` set to `ldap`, `ldaps` or `on`, `ServerAddr` is the domain: the SRV records are tried in
//!   priority order (weighted random within a priority) and the first server that connects wins.
//! * **Timeouts**: `Connect` dials with 30 s and arms a 30 s read/write timeout; a `Conn` made by `Dial*` has no
//!   read timeout until `SetTimeout` is called. A timed-out request does not close the connection.
//! * **Validation** (`Validate*`) never panics and reports through [`Validation`](pkg::ldap::Validation); it writes
//!   the computed (private) base-DN and attribute lists into the `Config`, idempotently, and clears them when the
//!   corresponding setting is invalid. `Validate` talks to the directory, `ValidateOffline` only parses.
//! * `Conn` is a single-request-at-a-time synchronous client (`&mut self`); it is `Send`, not `Sync`.
//!
//! # Process-wide state
//!
//! None. The SRV resolver is `Config::Resolver` (default: none, `/etc/resolv.conf` is used).
//! The rustls provider is aws-lc-rs and is passed explicitly, no process default provider is required.
//!
//! Internals (the BER codec, `LDAPResult`, `ConnStream`, the DN decoder helpers) are private.
// The reference-derived public names (`ParseDN`, `Conn::Bind`, `LDAPResultSuccess`, ...) are the
// contract.
#![warn(unused_must_use)]

pub(crate) use s3lite_kernel::domain;
mod prelude;

pub mod pkg;
