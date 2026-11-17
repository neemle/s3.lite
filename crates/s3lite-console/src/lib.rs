//! s3lite-console (rank R8, optional feature crate): the web console inbound adapter. It serves the built Angular
//! console and the `/api/v1` REST API (`web/swagger.yml`) over hyper, and carries the adapters that implement the
//! console's own backend ports over the object-layer port. The crate is optional: a server built without it has no
//! console listener; nothing else in the workspace depends on it except the composition root.
//!
//! # Contract tier
//! Tier 2 (owner directives ef978715, e3280055): the console REST API is kept while it is cheap to keep. Its shapes
//! follow `web/swagger.yml` and the Go console (Go-compatible JSON, `omitempty` semantics); they are not a stable
//! integration surface and will be replaced by the server's own versioned REST API (`/api/v1`, owner directive b07d4c57).
//! The Rust trait signatures are an internal contract.
//!
//! # What is served
//! * `GET /` and every other `GET`/`HEAD` path outside `/api/v1`: static files of the Angular build
//!   ([`console::static_files`]; directory `S3LITE_CONSOLE_DIR`, else `web/ng/dist/s3lite-console/browser`; paths cannot
//!   leave it).
//! * `/api/v1/login` (form strategy), `/api/v1/logout`, `/api/v1/session`: session cookie `token` (HttpOnly, 12 h) or a
//!   `Bearer` token; sessions live in memory ([`console::sessions`]), tokens are 32 random bytes in hex.
//! * `/api/v1/buckets*`, `/api/v1/buckets/{name}/objects*`: bucket and object operations through [`ConsoleBackend`].
//! * the IAM routes (users, groups, policies, service accounts, access rules) through [`IamBackend`]; the operations
//!   that talk to the server's own admin and S3 APIs (bucket configuration, replication, tiers, KMS, config, ...) through
//!   [`console::server_port::ServerApi`] (before the root wires it: every call answers `503 Server not initialized`).
//! * `/ws/objectManager`: the websocket the object browser uses for uploads and downloads of many objects.
//! * everything else under `/api/v1` answers like the Go console (404 / 405 JSON bodies).
//! Every protected route authorizes the action against the policies of the session identity before it reaches a port.
//!
//! # Ports consumed
//! | port | owner | implemented by |
//! |---|---|---|
//! | [`ConsoleBackend`] (buckets, objects, admin info, root login) | this crate ([`console::backend`]) | [`console_objects::ObjectLayerBackend`] over `s3lite_ports::ports::object::ObjectLayer` |
//! | [`IamBackend`] (login, authorization, users, groups, policies, service accounts) | this crate ([`console::iam_port`]) | the root crate (`adapters::console_iam::IamSysBackend`, over the IAM system) |
//! | [`console::server_port::ServerApi`] (admin / S3 calls signed with the session user's keys) | this crate | [`console_objects::Loopback`], an HTTP client of the server's own listener |
//! | [`env::ConsoleEnv`] | this crate ([`env`]) | the root (`s3lite-app`, `adapters::console_env`), injected by constructor |
//!
//! # The env trait
//! [`env::ConsoleEnv`] carries the little server state the console reads: the S3 error mapper (`toAPIError`), the
//! endpoint and build constants, the boot time, the data-usage snapshot and the TLS settings of the S3 listener. The
//! root implements it and passes one `Arc<dyn ConsoleEnv>` to [`console_objects::ObjectLayerBackend::new`] and
//! `shims::consoleapi::Server::UseEnv`; nothing is installed process-wide. [`env::DetachedEnv`] is the safe default
//! for library use and tests (errors map to 500, empty endpoint, `unknown` build, no usage, no TLS).
//!
//! # Process-wide state of this crate
//! None. The Go `console` package globals (`GlobalRootCAs`, `GlobalPublicCerts`, `GlobalTLSCertsManager`, `LogInfo` /
//! `LogError`, `Port` / `Hostname` / `TLSPort`, `GlobalCertsDir` / `GlobalCertsCADir`, `GlobalSrvConfig`) were never
//! read by the console except the certificates manager, which is now `Server::UseTlsCerts`; the others are deleted.
//!
//! # Panics and failure
//! Each connection is one task and each request one future: a panicking port implementation or handler is caught per
//! request ([`console::ConsoleApp::dispatch`]) and answers `500 {"message":"internal error"}`; the connection, the
//! accept loop and the session store are unaffected. Failed logins sleep 300 ms before answering, and login attempts are throttled per source address (`console::login_limiter`, 20 attempts then 10 per minute, `429` + `Retry-After`; `X-Forwarded-For` / `X-Real-IP` only from the trusted proxies of the server).
//! Request bodies are size-limited per route (`413` above the limit). Accept errors back off 100 ms and never stop the
//! loop; `Server::Shutdown` cancels the accept loop.
//!
//! # Back references
//! None to the root crate. The moved files keep their `crate::vendor::..`, `crate::internal::..`, `crate::ports` paths
//! through the private seam at the bottom of this file (technique E1 of the split plan).
//!
//! # Tests
//! `tests/it` drives the adapter over real loopback sockets against in-memory doubles of the two ports (REST contract,
//! authorization, panic paths, shims) and drives `ObjectLayerBackend` over the fake `ObjectLayer` of the s3lite-ports
//! doubles; `tests/env.rs` pins the env port.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
pub mod prelude;
pub mod env;
pub mod console;
pub mod console_objects;
pub mod shims;

pub use console::{ConsoleBackend, IamBackend};

// Layered seam (technique E1 of the split plan): the moved files keep their `crate::vendor::..`, `crate::internal::..`,
// `crate::madmin`, `crate::s3_client` paths; these private re-exports resolve them to the lower crates.
pub(crate) use s3lite_gostd::vendor;
pub(crate) use s3lite_madmin as madmin;
pub(crate) use s3lite_s3client as s3_client;
pub(crate) use s3lite_ports::ports;
pub(crate) mod internal {
    pub use s3lite_hash::internal::hash;
    pub use s3lite_http::internal::http;
}
pub(crate) use s3lite_kernel::domain;
