//! The items of other `cmd` stems that the etcd stem uses (relocated here to cut the back edge into the root crate).
#![warn(unused_must_use)]
#![warn(unused_must_use)]
use std::time::Duration;
use base64::Engine as _;
use s3lite_ctx::Ctx;
use s3lite_logger::internal::logger;

/// defaultContextTimeout - timeout of one etcd request (Go `cmd/iam-etcd-store.go`).
pub const DEFAULT_CONTEXT_TIMEOUT: Duration = Duration::from_secs(30);

/// options - key options of a save (Go `cmd/iam-store.go`).
#[derive(Default, Clone)]
pub struct Options {
    pub ttl: i64, // expiry in seconds
}

/// etcdLogIf - logs `err` under the subsystem "etcd" (Go `cmd/logging.go`).
pub fn etcd_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_if(ctx, logger::Subsys::ETCD, error, err_kind);
}

/// etcdLogOnceIf - like `etcdLogIf`, once per (id, error) pair.
pub fn etcd_log_once_if(ctx: &Ctx, error: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    logger::subsys_log_once_if(ctx, logger::Subsys::ETCD, error, id, err_kind);
}

// ConfigError - failures of the config store (object layer or etcd).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum ConfigError {
    /// ConfigError::NotFound - the sentinel for a missing config key (Go `cmd/config-common.go`).
    #[error("config file not found")]
    NotFound,
}

