//! Go package `internal/config`. The core (KV/KVS model, parse/help, plain sub-systems) lives in crate `s3lite-config`
//! and is re-exported here under the old paths; only the sub-trees that need higher crates (logger, http, kms, event,
//! etcd) are still modules of this crate.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_ctx::Ctx;

pub use s3lite_config::internal::config::*;

pub use s3lite_etcd::internal::config::{dns, etcd};
pub use s3lite_idp::internal::config::identity;
pub use s3lite_notify::internal::config::{lambda, notify};
pub use s3lite_idp::internal::config::policy;
mod crypto;
pub use crypto::*;

/// s3lite-config sits below the logger: hand it the "log once" sink (called once from `bootstrap::init_all`).
pub fn install_hooks() {
    storageclass::SetLogOnceHook(|err, id| crate::internal::logger::LogOnceIf(&Ctx::background(), "config", err, id, &[]));
}
