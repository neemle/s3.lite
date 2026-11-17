//! s3lite-services (rank R7): the application/service layer of the server, i.e. the Go package `cmd` without its inbound
//! (HTTP/grid) handlers, routers and process start-up. One coarse crate on purpose: the services form one strongly
//! connected group (the erasure object engine reaches bucket metadata, versioning, lifecycle, replication, notification,
//! heal and IAM, and they reach the object layer back), so the stems move together and keep their cyclic references
//! internally instead of inventing hooks inside the cycle. Fine-grained crates are peeled off later, one context at a
//! time, once each lateral edge has a port.
//!
//! # What lives here (stems of the namespace [`cmd`], the Go file names are kept)
//! * the object engine remainder on top of `s3lite-erasure`: `erasure_object`, `erasure_multipart*`, `erasure_healing`,
//!   `erasure_sets`, `erasure_server_pool*` (pools, decommission, rebalance, lifecycle, locks), `prepare_storage`,
//!   `metacache_set`/`metacache_server_pool` (listing on top of `s3lite-metacache`), `namespace_lock`, `local_locker`;
//! * the contexts: IAM (`iam*`), bucket metadata and per-bucket configuration (`bucket_*`), replication, site
//!   replication, lifecycle/restore, tiering, scanner and data usage, heal and MRF, batch jobs, notification
//!   (`notification`, `event_notification`), cluster services, config (`config*`), KMS usage (`encryption_v1`), metrics
//!   (`metrics*`), the peer/storage/lock REST clients and the update helpers;
//! * the process-wide state: `app_state` (`AppState`, one `static` behind `app()`; the `globalXxx` statics of the Go port are its
//!   fields, grouped per context, see `cmd::app_state`), the remaining constants in `globals`, and `build_constants`;
//! * the protocol vocabulary the services share with the handlers: S3 and admin error mapping (`api_errors`,
//!   `api_response`, `api_headers`), request authentication (`auth_handler*`), HTTP stats and tracing, the batch job
//!   engine (`batch_handlers`), the Veeam SOS objects, the realtime/resource metric collectors, speed tests, and
//!   [`cmd::shared_with_handlers`], the symbols the Go package keeps in handler files but the services need.
//!
//! # What lives in `s3lite-api` and the root (the inbound side, W6)
//! The S3 handlers (`object_*`, `bucket_*_handlers`, ...), the admin handlers and router, STS, the internode servers
//! (`peer_rest_server`, `storage_rest_server`, `lock_rest_server`, `peer_s3_server`, `bootstrap_peer_server`, grid
//! registration), the metrics/health routers and the middleware (`generic_handlers`) live in `s3lite-api`; the process
//! entry (`main`/`server_main`/`common_main`), the console and gateway adapters and the installers are the root package
//! (a binary-only composition root since W7). The few `impl adminAPIHandlers` / `impl storageRESTServer` blocks that sat inside service files
//! moved the other way (`batch_admin_handlers`, `iam_replication_admin_handlers`, `erasure_multipart_admin_handlers`,
//! `metacache_walk_rest`).
//!
//! # Contract tier
//! Tier 1 for everything that reaches a disk or the wire (xl.meta, format.json, the bucket-config object names such as
//! `policy.json`, the grid/storage/peer/lock REST payloads, msgp/gob, wire error sentinels); the golden tests of the
//! root crate read volumes written by the Go server through this crate and must stay green. The Rust API is tier 2: it
//! keeps the Go shape (`&Ctx` first, `anyhow::Result`, Go spelling).
//!
//! # Environment and back edges
//! None of the services reaches into the root crate: the 957 references into `globals` and the ~100 other symbols that
//! used to live in inbound stems were resolved by moving the symbol or the stem down. The one hook that remains is the
//! installation of the lower crates' environments ([`envs::install_lower_envs`], called from the root `bootstrap::init_all`):
//! the `*Env` traits of `s3lite-types`, `s3lite-rpc-client`, `s3lite-metacache`, `s3lite-xl-storage` and
//! `s3lite-erasure` read the statics of this crate, so the installers live here too.
//!
//! # Facades
//! None: the root package has no facade modules since W7. The binary and the integration tests import this crate's
//! `cmd` namespace (reached through `s3lite_api::cmd::*`, which re-exports it) and the lower crates directly. Items that
//! the root needs were widened from `pub(crate)`/`pub(super)` to `pub`.
//!
//! # First-start bootstrap
//! [`first_start`] (DOS-81): the `S3LITE_DEFAULT_BUCKETS` / `S3LITE_DEFAULT_ACCESS_KEY` bootstrap of a fresh deployment (spec
//! parser, idempotent applier, and the server half over the object layer, IAM and the namespace lock); `serverMain` calls
//! `first_start::server::run_server_bootstrap`.
//! s3lite-services (rank R7): the application/service layer of the server.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
pub mod prelude;
pub mod envs;
pub mod first_start;
pub mod cmd;
pub mod internal;
pub mod vendor;
pub mod pkg;
pub mod ports;
pub mod domain;

// Go-io adapter macros live in the gostd crate; the moved stems keep their `crate::impl_io_*!` paths.
pub use s3lite_grid::{impl_RoundTripper_inherent, impl_RoundTripper_msgp, impl_RoundTripper_serde};
pub use s3lite_madmin as madmin;
pub use s3lite_s3client as s3_client;
pub use s3lite_sio as sio;
pub use s3lite_crypto::kms_go;
