//! PORT OF go-src/cmd/logging.go (226 lines)
#![warn(unused_must_use)]

use crate::internal::grid;
use crate::internal::logger;
use s3lite_ctx::Ctx;

// errors.Is(err, grid.ErrDisconnected)
fn is_err_disconnected(err: impl logger::AsLogErr) -> bool {
    let err = err.as_log_err();
    err.is_some_and(|err| logger::error_matches(err, &grid::err_disconnected()))
}

pub fn proxy_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_if(ctx, "proxy", err, err_kind);
}

pub fn repl_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_if(ctx, "replication", err, err_kind);
}

pub(crate) fn repl_log_once_if(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_once_if(ctx, "replication", err, id, err_kind);
}

pub(crate) fn iam_log_once_if(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_once_if(ctx, "iam", err, id, err_kind);
}

pub fn iam_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    let err = err.as_log_err();
    if !is_err_disconnected(err) {
        logger::log_if(ctx, "iam", err, err_kind);
    }
}

pub(crate) fn iam_log_event(ctx: &Ctx, msg: &str, args: &[&dyn std::fmt::Display]) {
    logger::event(ctx, "iam", msg, args);
}

pub(crate) fn rebalance_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_if(ctx, "rebalance", err, err_kind);
}

pub(crate) fn rebalance_log_event(ctx: &Ctx, msg: impl AsRef<str>, args: &[&dyn std::fmt::Display]) {
    let msg: &str = msg.as_ref();
    logger::event(ctx, "rebalance", msg, args);
}

pub fn admin_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_if(ctx, "admin", err, err_kind);
}

pub fn auth_n_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_if(ctx, "authN", err, err_kind);
}

pub(crate) fn auth_z_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_if(ctx, "authZ", err, err_kind);
}

pub fn peers_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    let err = err.as_log_err();
    if !is_err_disconnected(err) {
        logger::log_if(ctx, "peers", err, err_kind);
    }
}

pub(crate) fn peers_log_always_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    let err = err.as_log_err();
    if !is_err_disconnected(err) {
        logger::log_always_if(ctx, "peers", err, err_kind);
    }
}

pub(crate) fn peers_log_once_if(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    let err = err.as_log_err();
    if !is_err_disconnected(err) {
        logger::log_once_if(ctx, "peers", err, id, err_kind);
    }
}

pub fn bug_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_if(ctx, logger::Subsys::INTERNAL, err, err_kind);
}

pub(crate) fn healing_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_if(ctx, "healing", err, err_kind);
}

pub(crate) fn healing_log_event(ctx: &Ctx, msg: &str, args: &[&dyn std::fmt::Display]) {
    logger::event(ctx, "healing", msg, args);
}

pub(crate) fn healing_log_once_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_if(ctx, "healing", err, err_kind);
}

pub fn batch_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_if(ctx, "batch", err, err_kind);
}

pub(crate) fn batch_log_once_if(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_once_if(ctx, "batch", err, id, err_kind);
}

pub fn boot_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_if(ctx, logger::Subsys::BOOTSTRAP, err, err_kind);
}

pub fn boot_log_once_if(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    logger::subsys_log_once_if(ctx, logger::Subsys::BOOTSTRAP, err, id, err_kind);
}

pub fn dns_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_if(ctx, "dns", err, err_kind);
}

pub fn internal_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_if(ctx, logger::Subsys::INTERNAL, err, err_kind);
}

pub(crate) fn internal_log_once_if(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    logger::subsys_log_once_if(ctx, logger::Subsys::INTERNAL, err, id, err_kind);
}

pub(crate) fn transition_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_if(ctx, "transition", err, err_kind);
}

pub fn config_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_if(ctx, "config", err, err_kind);
}

pub fn config_log_once_if(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_once_if(ctx, "config", err, id, err_kind);
}

pub(crate) fn config_log_once_console_if(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_once_console_if(ctx, "config", err, id, err_kind);
}

pub fn scanner_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_if(ctx, "scanner", err, err_kind);
}

pub fn scanner_log_once_if(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_once_if(ctx, "scanner", err, id, err_kind);
}

pub(crate) fn ilm_log_once_if(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_once_if(ctx, "ilm", err, id, err_kind);
}

pub fn enc_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_if(ctx, logger::Subsys::ENCRYPTION, err, err_kind);
}

pub fn enc_log_once_if(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    logger::subsys_log_once_if(ctx, logger::Subsys::ENCRYPTION, err, id, err_kind);
}

pub fn storage_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_if(ctx, logger::Subsys::STORAGE, err, err_kind);
}

pub fn storage_log_always_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_always_if(ctx, logger::Subsys::STORAGE, err, err_kind);
}

pub fn storage_log_once_if(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    logger::subsys_log_once_if(ctx, logger::Subsys::STORAGE, err, id, err_kind);
}

pub(crate) fn decom_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_if(ctx, "decom", err, err_kind);
}

pub(crate) fn decom_log_once_if(ctx: &Ctx, err: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_once_if(ctx, "decom", err, id, err_kind);
}

pub(crate) fn decom_log_event(ctx: &Ctx, msg: &str, args: &[&dyn std::fmt::Display]) {
    logger::event(ctx, "decom", msg, args);
}

// etcdLogIf / etcdLogOnceIf live in crate s3lite-etcd (re-exported by cmd::etcd).

pub(crate) fn metrics_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_if(ctx, "metrics", err, err_kind);
}

pub fn s3_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_if(ctx, "s3", err, err_kind);
}

pub fn shutdown_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_if(ctx, "shutdown", err, err_kind);
}

pub fn sts_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_if(ctx, "sts", err, err_kind);
}

pub(crate) fn tier_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_if(ctx, "tier", err, err_kind);
}

pub fn kms_log_if(ctx: &Ctx, err: impl logger::AsLogErr, err_kind: &[&str]) {
    let err = err.as_log_err();
    logger::log_if(ctx, "kms", err, err_kind);
}

