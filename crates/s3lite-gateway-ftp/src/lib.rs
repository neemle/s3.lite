//! s3lite-gateway-ftp (rank R8, optional feature crate): the FTP and SFTP gateways. They translate file-transfer
//! commands into S3 calls against the server's own listener (`127.0.0.1:<port>`), signed with the keys of the user who
//! logged in, so every request is authorized, audited and replicated like any other S3 request. The crate is optional: a
//! server built without it has no `--ftp` / `--sftp` listeners; only the composition root depends on it.
//!
//! # Contract tier
//! The wire follows the standards (owner directive e3280055, tier 3): FTP (RFC 959 with passive and active data
//! connections, explicit FTPS, FEAT, SIZE, MDTM, REST, MLSD) and SFTP v3 over SSH. The protocol engines are crates:
//! `libunftp` serves FTP, `russh` the SSH transport and `russh-sftp` the SFTP packets; this crate holds what the Go server
//! code did around them. The Rust surface is an internal contract (tier 2).
//!
//! # What is served
//! * [`cmd::startFTPServer`] / [`cmd::startSFTPServer`]: parse the `--ftp=` / `--sftp=` arguments (an invalid argument is
//!   fatal at startup, like Go), build the listener and serve until the process ends.
//! * [`cmd::ftp_server_driver`]: the `libunftp` storage backend: `metadata`, `list`, `get` (with `REST` offsets), `put` (no
//!   append), `del`, `rmd` (bucket or prefix), `mkd` (bucket or `prefix/` key), `cwd`, and `checkPasswd` behind the
//!   authenticator; `rename` is not implemented. A path is `/bucket/key...`; `/` lists the buckets and deleting it is refused.
//! * [`cmd::sftp_session`]: the `russh-sftp` request handler over an `SftpBackend` (handles, statuses, listings).
//! * [`cmd::sftp_server_driver`]: the `SftpBackend` over S3 (`file_read` through a block cache, `file_write` assembling
//!   out-of-order writes into one streaming upload, `file_cmd` Mkdir / Remove / Rmdir, `file_list`, `file_stat`). Setstat,
//!   Rename, Link and Symlink answer "operation unsupported". Writes more than 100 MiB ahead of the stream are refused.
//! * [`cmd::sftp_server`]: SSH authentication (`authenticateSSHConnection`: built-in users by password, `=svc` and `=ldap`
//!   user suffixes, LDAP password / `sshPublicKey` attribute logins, trusted user CA certificates) and the algorithm
//!   lists / filters of `--sftp=...-algos`.
//! * [`pkg::sftp`]: the SFTP listener front end (option validation, bind, accept loop, SSH handshake deadline);
//!   [`pkg::ssh_server`] is its russh connection handler.
//!
//! # Ports consumed
//! The gateways do not use the `ObjectLayer` port: they are S3 clients (`s3lite-s3client`) of the listener, which keeps
//! authorization, trace, replication and quota on the one request path. What they need from the server comes through
//! [`env::GatewayEnv`] (owned here, implemented by the root in `adapters::gateway_env`, handed over inside one
//! [`env::GatewayCtx`] to `startFTPServer` / `startSFTPServer`):
//! * listener facts: port, TLS, region, node name, TLS key / certificate files, the welcome banner, the HTTP transport;
//! * the trace pipe (`publish_trace`): every FTP / SFTP call is published as a `TraceInfo` of type FTP;
//! * the identity store: `ldap_enabled`, `user`, `service_account`, `ldap_bind`, `ldap_lookup`, `ldap_policy_count`,
//!   `ldap_expiry` and `issue_ldap_credentials` (mints, stores and replicates temporary credentials for an LDAP login).
//!
//! # The env trait
//! [`env::GatewayCtx`] owns the `Arc<dyn GatewayEnv>` the root passes in; nothing is installed process-wide.
//! [`env::DetachedEnv`] (library use, tests) answers with the defaults: port 9000, no TLS, no trace sink and an
//! identity store that knows nobody, so every login is refused and nothing is issued. The login flow itself (suffix routing, secret comparison in constant time,
//! "temporary credentials cannot log in", policy check, claim building) stays in this crate; only the IAM lookups and
//! the credential issue go through the trait.
//!
//! # Process-wide state of this crate
//! None that is mutable: the trusted user CA key (`--sftp=trusted-user-ca-key=...`) and the client transport (created on
//! first use from the env) live in the [`env::GatewayCtx`]; the metrics recorders `ftpMetrics` / `sftpMetrics` are
//! values the drivers build from it.
//!
//! # Panics and failure
//! The command handlers return errors for bad client input (empty bucket, wrong flags, offsets too far ahead, gaps in an
//! upload at close) and do not panic on it. `authenticateSSHConnection` unwraps the key when neither password nor key
//! is given and a trusted CA is configured; the SSH layer always supplies one of the two, so the case is unreachable
//! (documented, pre-existing). `sftp` accept / handshake errors are logged once per kind and never stop the listener.
//!
//! # Back references
//! None to the root crate. The Go `cmd` namespace of the moved stems is the crate-local [`cmd`] module (technique E3 of
//! the split plan); the helpers they shared with other stems moved down (`retainSlash`, `path2BucketObject`,
//! `pathClean` into `s3lite-kernel`, the LDAP claim names into `s3lite-types`).
//!
//! # Tests
//! `tests/it` runs the FTP driver and the SFTP handlers against an in-memory S3 endpoint and an env double, checks which
//! credentials and `X-Forwarded-For` each S3 request carries, and holds the moved SFTP server / listener tests;
//! `tests/ldap_login.rs` covers the LDAP flows; `tests/pre_start.rs` the detached defaults.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
// Go-io adapter macros live in the gostd crate; the old `crate::impl_io_*!` paths keep working.
pub mod prelude;
pub mod env;
pub mod cmd;
pub mod pkg;

// Layered seam (technique E1 of the split plan): the moved stems keep their `crate::vendor::..`, `crate::internal::..`,
// `crate::madmin`, `crate::s3_client` paths; these private re-exports resolve them to the lower crates.
pub(crate) use s3lite_gostd::vendor;
pub(crate) use s3lite_madmin as madmin;
pub(crate) use s3lite_s3client as s3_client;
pub(crate) mod internal {
    pub use s3lite_auth::auth;
    pub use s3lite_kernel::internal::ioutil;
    pub use s3lite_logger::internal::logger;
}
pub(crate) use s3lite_kernel::domain;
