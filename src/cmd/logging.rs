//! PORT OF go-src/cmd/logging.go (226 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::grid;
use crate::internal::logger;
use crate::vendor::context::Context;

// errors.Is(err, grid.ErrDisconnected)
fn isErrDisconnected(err: impl logger::AsLogErr) -> bool {
    let err = err.as_log_err();
    match err {
        Some(err) => logger::errors_Is(err, &grid::errDisconnected()),
        None => false,
    }
}

pub fn proxyLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "proxy", err, errKind);
}

pub fn replLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "replication", err, errKind);
}

pub fn replLogOnceIf(ctx: &Context, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceIf(ctx, "replication", err, id, errKind);
}

pub fn iamLogOnceIf(ctx: &Context, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceIf(ctx, "iam", err, id, errKind);
}

pub fn iamLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    if !isErrDisconnected(err) {
        logger::LogIf(ctx, "iam", err, errKind);
    }
}

pub fn iamLogEvent(ctx: &Context, msg: &str, args: &[&dyn std::fmt::Display]) {
    logger::Event(ctx, "iam", msg, args);
}

pub fn rebalanceLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "rebalance", err, errKind);
}

pub fn rebalanceLogEvent(ctx: &Context, msg: impl AsRef<str>, args: &[&dyn std::fmt::Display]) {
    let msg: &str = msg.as_ref();
    logger::Event(ctx, "rebalance", msg, args);
}

pub fn adminLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "admin", err, errKind);
}

pub fn authNLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "authN", err, errKind);
}

pub fn authZLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "authZ", err, errKind);
}

pub fn peersLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    if !isErrDisconnected(err) {
        logger::LogIf(ctx, "peers", err, errKind);
    }
}

pub fn peersLogAlwaysIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    if !isErrDisconnected(err) {
        logger::LogAlwaysIf(ctx, "peers", err, errKind);
    }
}

pub fn peersLogOnceIf(ctx: &Context, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    if !isErrDisconnected(err) {
        logger::LogOnceIf(ctx, "peers", err, id, errKind);
    }
}

pub fn bugLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "internal", err, errKind);
}

pub fn healingLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "healing", err, errKind);
}

pub fn healingLogEvent(ctx: &Context, msg: &str, args: &[&dyn std::fmt::Display]) {
    logger::Event(ctx, "healing", msg, args);
}

pub fn healingLogOnceIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "healing", err, errKind);
}

pub fn batchLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "batch", err, errKind);
}

pub fn batchLogOnceIf(ctx: &Context, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceIf(ctx, "batch", err, id, errKind);
}

pub fn bootLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "bootstrap", err, errKind);
}

pub fn bootLogOnceIf(ctx: &Context, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceIf(ctx, "bootstrap", err, id, errKind);
}

pub fn dnsLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "dns", err, errKind);
}

pub fn internalLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "internal", err, errKind);
}

pub fn internalLogOnceIf(ctx: &Context, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceIf(ctx, "internal", err, id, errKind);
}

pub fn transitionLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "transition", err, errKind);
}

pub fn configLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "config", err, errKind);
}

pub fn configLogOnceIf(ctx: &Context, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceIf(ctx, "config", err, id, errKind);
}

pub fn configLogOnceConsoleIf(ctx: &Context, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceConsoleIf(ctx, "config", err, id, errKind);
}

pub fn scannerLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "scanner", err, errKind);
}

pub fn scannerLogOnceIf(ctx: &Context, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceIf(ctx, "scanner", err, id, errKind);
}

pub fn ilmLogOnceIf(ctx: &Context, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceIf(ctx, "ilm", err, id, errKind);
}

pub fn encLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "encryption", err, errKind);
}

pub fn encLogOnceIf(ctx: &Context, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceIf(ctx, "encryption", err, id, errKind);
}

pub fn storageLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "storage", err, errKind);
}

pub fn storageLogAlwaysIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogAlwaysIf(ctx, "storage", err, errKind);
}

pub fn storageLogOnceIf(ctx: &Context, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceIf(ctx, "storage", err, id, errKind);
}

pub fn decomLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "decom", err, errKind);
}

pub fn decomLogOnceIf(ctx: &Context, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceIf(ctx, "decom", err, id, errKind);
}

pub fn decomLogEvent(ctx: &Context, msg: &str, args: &[&dyn std::fmt::Display]) {
    logger::Event(ctx, "decom", msg, args);
}

pub fn etcdLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "etcd", err, errKind);
}

pub fn etcdLogOnceIf(ctx: &Context, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceIf(ctx, "etcd", err, id, errKind);
}

pub fn metricsLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "metrics", err, errKind);
}

pub fn s3LogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "s3", err, errKind);
}

pub fn sftpLogOnceIf(ctx: &Context, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceIf(ctx, "sftp", err, id, errKind);
}

pub fn shutdownLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "shutdown", err, errKind);
}

pub fn stsLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "sts", err, errKind);
}

pub fn tierLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "tier", err, errKind);
}

pub fn kmsLogIf(ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "kms", err, errKind);
}

// KMSLogger permits access to kms module specific logging
#[derive(Debug, Clone, Copy, Default)]
pub struct KMSLogger {}

impl KMSLogger {
    // LogOnceIf is the implementation of LogOnceIf, accessible using the Logger interface
    pub fn LogOnceIf(&self, ctx: &Context, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
        let err = err.as_log_err();
        logger::LogOnceIf(ctx, "kms", err, id, errKind);
    }

    // LogIf is the implementation of LogIf, accessible using the Logger interface
    pub fn LogIf(&self, ctx: &Context, err: impl logger::AsLogErr, errKind: &[&str]) {
        let err = err.as_log_err();
        logger::LogIf(ctx, "kms", err, errKind);
    }
}
