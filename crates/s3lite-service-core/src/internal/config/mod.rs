//! Go package `internal/config`. The core (KV/KVS model, parse/help, plain sub-systems) lives in crate `s3lite-config`
//! and is re-exported here under the old paths; only the sub-trees that need higher crates (logger, http, kms, event,
//! etcd) are still modules of this crate.
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;

pub use s3lite_config::internal::config::*;

pub use s3lite_etcd::internal::config::{dns, etcd};
pub use s3lite_idp::internal::config::identity;
pub use s3lite_notify::internal::config::notify;
pub use s3lite_idp::internal::config::policy;
pub mod crypto;
pub use crypto::*;

/// s3lite-config sits below the logger: hand it the "log once" sink (called once from `bootstrap::init_all`).
pub fn install_hooks() {
    storageclass::set_log_once_hook(|error, id| crate::internal::logger::log_once_if(&Ctx::background(), "config", error, id, &[]));
}

#[cfg(test)]
#[path = "storageclass_hooks_tests.rs"]
mod storageclass_hooks_tests;
