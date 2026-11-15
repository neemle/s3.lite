//! The items of other `cmd` stems that the etcd stem uses (relocated here to cut the back edge into the root crate).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]
use crate::prelude::*;
use crate::vendor::context::Context;
use s3lite_logger::internal::logger;

/// defaultContextTimeout - timeout of one etcd request (Go `cmd/iam-etcd-store.go`).
pub const defaultContextTimeout: Duration = Duration::from_secs(30);

/// options - key options of a save (Go `cmd/iam-store.go`).
#[derive(Default, Clone)]
pub struct options {
    pub ttl: i64, // expiry in seconds
}

/// etcdLogIf - logs `err` under the subsystem "etcd" (Go `cmd/logging.go`).
pub fn etcdLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    logger::SubsysLogIf(ctx, logger::Subsys::ETCD, err, errKind);
}

/// etcdLogOnceIf - like `etcdLogIf`, once per (id, error) pair.
pub fn etcdLogOnceIf(ctx: &Context, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    logger::SubsysLogOnceIf(ctx, logger::Subsys::ETCD, err, id, errKind);
}

// ConfigError - failures of the config store (object layer or etcd).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum ConfigError {
    /// ConfigError::NotFound - the sentinel for a missing config key (Go `cmd/config-common.go`).
    #[error("config file not found")]
    NotFound,
}

s3lite_gostd::typed_error_copy!(ConfigError);
