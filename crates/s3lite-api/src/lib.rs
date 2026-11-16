//! s3lite-api (rank R8): the inbound layer of the server, i.e. the Go package `cmd` handlers, routers and middleware on
//! top of the application crate `s3lite-services` (R7). One coarse crate on purpose (owner decision: coarse crates
//! first); the stems keep their Go names and the layered `cmd` namespace, so the handlers still see the services through
//! `use super::*`.
//!
//! # What lives here (stems of [`cmd`])
//! * S3 API: `object_handlers(_common)`, `object_multipart_handlers`, `object_lambda_handlers`, `bucket_*_handlers`,
//!   `bucket_replication_handlers`, `acl_handlers`, `s3_zip_handlers`, `postpolicyform`, `listen_notification_handlers`,
//!   `copy_part_range`, `api_resources`, `crossdomain_xml_handler`, `dummy_handlers`, `api_router` (S3 route table and
//!   bucket CORS);
//! * admin API: `admin_handlers*` (users, config-kv, IDP, pools, site replication), `admin_bucket_handlers`,
//!   `batch_admin_handlers`, `iam_replication_admin_handlers`, `erasure_multipart_admin_handlers`, `tier_handlers`,
//!   `kms_handlers`/`kms_router`, `rebalance_admin`, `admin_router`; STS: `sts_handlers`, `sts_datatypes`, `sts_errors`;
//! * middleware and composition of the routers: `generic_handlers(_contrib)` (request-id, tracing, auth, limits,
//!   throttling, CORS, forwarding), `routers` (`registerDistErasureRouters`, `globalMiddlewares`);
//! * internode servers: `storage_rest_server(_guard)`, `peer_rest_server`, `lock_rest_server`, `peer_s3_server`,
//!   `bootstrap_peer_server`, `metacache_walk_rest`, `grid` (handler registration of the grid manager);
//! * endpoints: `healthcheck_handler`/`healthcheck_router`, `metrics_router`, `metrics_v3_handler`;
//! * the update helpers (`update`, `update_notifier`): the admin and peer handlers of `ServerUpdate` use them, and the
//!   static `currentReleaseTime` that the start-up code initialises lives with them.
//!
//! # Contract tier
//! Tier 1 for everything that reaches the wire: the S3 and admin REST surface (S3 follows the AWS standard), the
//! storage/peer/lock/bootstrap REST payloads and grid handler ids, the wire-carried error sentinel strings. The Rust API
//! of the crate is tier 2: it keeps the Go shape (`&Ctx` first, `anyhow::Result`, Go spelling).
//!
//! # What stays in the root package (the composition root, W7)
//! A binary-only package with no application logic: the process entry and its start-up glue (`cmd/`: `main`,
//! `server_main`, `common_main`, `signals`, `server_rlimit`, `server_startup_msg`, the `healthcheck_main` and `fmt_gen`
//! sub-commands, `console_globals`, the handle of the console server: the console crate has the same rank, so the api
//! crate cannot name it), `bootstrap/` (the installers `init_all` calls, in Go init order) and `adapters/` (the
//! implementations of the console and gateway ports over the process-wide state).
//!
//! # Environment and back edges
//! No hook towards the root: the api crate compiles on its own; the three symbols it used to reach in the root
//! (`currentReleaseTime`, the update helpers, `globalConsoleSrv`) were moved into the crate or out of the handlers.
//!
//! # Facades
//! None: since W7 the root package has no facade stems. The binary and the integration tests import
//! `s3lite_api::cmd::*` (the whole application and inbound `cmd` namespace) or the owning lower crate directly.
// The Send/Sync proof of the admin handler futures walks the recursive s3select AST types and sits at the default
// depth of 128: one more local in a madmin client future was enough to overflow it (E0275).
#![recursion_limit = "256"]
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
// The Send/Sync proof of the boxed admin handler futures walks the whole `AppState` (s3select ASTs are deep Box types):
// clippy's driver needs more than the default depth of 128 once a handler holds `&AppState` across an await.
#![recursion_limit = "256"]
pub mod cmd;

// The lower namespaces the moved stems name through `crate::...` are the ones of the application crate.
pub use s3lite_services::{domain, internal, pkg, ports, prelude, vendor};
pub use s3lite_services::{impl_RoundTripper_inherent, impl_RoundTripper_msgp, impl_RoundTripper_serde};
pub use s3lite_madmin as madmin;
pub use s3lite_s3client as s3_client;
pub use s3lite_sio as sio;
pub use s3lite_crypto::kms_go;
