//! PORT OF go-src/cmd/logging.go (226 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::grid;
use crate::internal::logger;
use s3lite_ctx::Ctx;

// errors.Is(err, grid.ErrDisconnected)
fn isErrDisconnected(err: impl logger::AsLogErr) -> bool {
    let err = err.as_log_err();
    match err {
        Some(err) => logger::errors_Is(err, &grid::errDisconnected()),
        None => false,
    }
}

pub fn proxyLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "proxy", err, errKind);
}

pub fn replLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "replication", err, errKind);
}

pub fn replLogOnceIf(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceIf(ctx, "replication", err, id, errKind);
}

pub fn iamLogOnceIf(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceIf(ctx, "iam", err, id, errKind);
}

pub fn iamLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    if !isErrDisconnected(err) {
        logger::LogIf(ctx, "iam", err, errKind);
    }
}

pub fn iamLogEvent(ctx: &Ctx, msg: &str, args: &[&dyn std::fmt::Display]) {
    logger::Event(ctx, "iam", msg, args);
}

pub fn rebalanceLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "rebalance", err, errKind);
}

pub fn rebalanceLogEvent(ctx: &Ctx, msg: impl AsRef<str>, args: &[&dyn std::fmt::Display]) {
    let msg: &str = msg.as_ref();
    logger::Event(ctx, "rebalance", msg, args);
}

pub fn adminLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "admin", err, errKind);
}

pub fn authNLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "authN", err, errKind);
}

pub fn authZLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "authZ", err, errKind);
}

pub fn peersLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    if !isErrDisconnected(err) {
        logger::LogIf(ctx, "peers", err, errKind);
    }
}

pub fn peersLogAlwaysIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    if !isErrDisconnected(err) {
        logger::LogAlwaysIf(ctx, "peers", err, errKind);
    }
}

pub fn peersLogOnceIf(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    if !isErrDisconnected(err) {
        logger::LogOnceIf(ctx, "peers", err, id, errKind);
    }
}

pub fn bugLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    logger::SubsysLogIf(ctx, logger::Subsys::INTERNAL, err, errKind);
}

pub fn healingLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "healing", err, errKind);
}

pub fn healingLogEvent(ctx: &Ctx, msg: &str, args: &[&dyn std::fmt::Display]) {
    logger::Event(ctx, "healing", msg, args);
}

pub fn healingLogOnceIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "healing", err, errKind);
}

pub fn batchLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "batch", err, errKind);
}

pub fn batchLogOnceIf(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceIf(ctx, "batch", err, id, errKind);
}

pub fn bootLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    logger::SubsysLogIf(ctx, logger::Subsys::BOOTSTRAP, err, errKind);
}

pub fn bootLogOnceIf(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    logger::SubsysLogOnceIf(ctx, logger::Subsys::BOOTSTRAP, err, id, errKind);
}

pub fn dnsLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "dns", err, errKind);
}

pub fn internalLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    logger::SubsysLogIf(ctx, logger::Subsys::INTERNAL, err, errKind);
}

pub fn internalLogOnceIf(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    logger::SubsysLogOnceIf(ctx, logger::Subsys::INTERNAL, err, id, errKind);
}

pub fn transitionLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "transition", err, errKind);
}

pub fn configLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "config", err, errKind);
}

pub fn configLogOnceIf(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceIf(ctx, "config", err, id, errKind);
}

pub fn configLogOnceConsoleIf(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceConsoleIf(ctx, "config", err, id, errKind);
}

pub fn scannerLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "scanner", err, errKind);
}

pub fn scannerLogOnceIf(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceIf(ctx, "scanner", err, id, errKind);
}

pub fn ilmLogOnceIf(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceIf(ctx, "ilm", err, id, errKind);
}

pub fn encLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    logger::SubsysLogIf(ctx, logger::Subsys::ENCRYPTION, err, errKind);
}

pub fn encLogOnceIf(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    logger::SubsysLogOnceIf(ctx, logger::Subsys::ENCRYPTION, err, id, errKind);
}

pub fn storageLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    logger::SubsysLogIf(ctx, logger::Subsys::STORAGE, err, errKind);
}

pub fn storageLogAlwaysIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    logger::SubsysLogAlwaysIf(ctx, logger::Subsys::STORAGE, err, errKind);
}

pub fn storageLogOnceIf(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    logger::SubsysLogOnceIf(ctx, logger::Subsys::STORAGE, err, id, errKind);
}

pub fn decomLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "decom", err, errKind);
}

pub fn decomLogOnceIf(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceIf(ctx, "decom", err, id, errKind);
}

pub fn decomLogEvent(ctx: &Ctx, msg: &str, args: &[&dyn std::fmt::Display]) {
    logger::Event(ctx, "decom", msg, args);
}

// etcdLogIf / etcdLogOnceIf live in crate s3lite-etcd (re-exported by cmd::etcd).

pub fn metricsLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "metrics", err, errKind);
}

pub fn s3LogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "s3", err, errKind);
}

pub fn sftpLogOnceIf(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogOnceIf(ctx, "sftp", err, id, errKind);
}

pub fn shutdownLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "shutdown", err, errKind);
}

pub fn stsLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "sts", err, errKind);
}

pub fn tierLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "tier", err, errKind);
}

pub fn kmsLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    logger::LogIf(ctx, "kms", err, errKind);
}

// KMSLogger permits access to kms module specific logging
#[derive(Debug, Clone, Copy, Default)]
pub struct KMSLogger {}

impl KMSLogger {
    // LogOnceIf is the implementation of LogOnceIf, accessible using the Logger interface
    pub fn LogOnceIf(&self, ctx: &Ctx, err: impl logger::AsLogErr, id: &str, errKind: &[&str]) {
        let err = err.as_log_err();
        logger::LogOnceIf(ctx, "kms", err, id, errKind);
    }

    // LogIf is the implementation of LogIf, accessible using the Logger interface
    pub fn LogIf(&self, ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
        let err = err.as_log_err();
        logger::LogIf(ctx, "kms", err, errKind);
    }
}
