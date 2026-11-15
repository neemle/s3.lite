//! The items of other `cmd` stems that the etcd stem uses (relocated here to cut the back edge into the root crate).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]
use crate::prelude::*;
use crate::vendor::context::Context;
use s3lite_logger::internal::logger;

/// defaultContextTimeout - timeout of one etcd request (Go `cmd/iam-etcd-store.go`).
pub const defaultContextTimeout: Duration = Duration::from_secs(30);

/// errConfigNotFound - the sentinel for a missing config key (Go `cmd/config-common.go`).
pub static errConfigNotFound: crate::vendor::errors::SentinelErr =
    crate::vendor::errors::SentinelErr::new("config file not found");

/// options - key options of a save (Go `cmd/iam-store.go`).
#[derive(Default, Clone)]
pub struct options {
    pub ttl: i64, // expiry in seconds
}

/// etcdLogIf - logs `err` under the subsystem "etcd" (Go `cmd/logging.go`).
pub fn etcdLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "etcd", err, errKind);
}

/// etcdLogOnceIf - like `etcdLogIf`, once per (id, error) pair.
pub fn etcdLogOnceIf(ctx: &Context, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceIf(ctx, "etcd", err, id, errKind);
}
