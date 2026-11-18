//! PORT OF go-src/cmd/logging.go (226 lines)
#![warn(unused_must_use)]

use crate::internal::grid;
use crate::internal::logger;
use s3lite_ctx::Ctx;

// errors.Is(err, grid.ErrDisconnected)
fn is_err_disconnected(error: impl logger::AsLogErr) -> bool {
    let error = error.as_log_err();
    error.is_some_and(|error| logger::error_matches(error, &grid::err_disconnected()))
}

pub fn proxy_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_if(ctx, "proxy", error, err_kind);
}

pub fn repl_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_if(ctx, "replication", error, err_kind);
}

pub(crate) fn repl_log_once_if(ctx: &Ctx, error: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_once_if(ctx, "replication", error, id, err_kind);
}

pub(crate) fn iam_log_once_if(ctx: &Ctx, error: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_once_if(ctx, "iam", error, id, err_kind);
}

pub fn iam_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    if !is_err_disconnected(error) {
        logger::log_if(ctx, "iam", error, err_kind);
    }
}

pub(crate) fn iam_log_event(ctx: &Ctx, message: &str, args: &[&dyn std::fmt::Display]) {
    logger::event(ctx, "iam", message, args);
}

pub(crate) fn rebalance_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_if(ctx, "rebalance", error, err_kind);
}

pub(crate) fn rebalance_log_event(ctx: &Ctx, message: impl AsRef<str>, args: &[&dyn std::fmt::Display]) {
    let message: &str = message.as_ref();
    logger::event(ctx, "rebalance", message, args);
}

pub fn admin_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_if(ctx, "admin", error, err_kind);
}

pub fn auth_n_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_if(ctx, "authN", error, err_kind);
}

pub(crate) fn auth_z_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_if(ctx, "authZ", error, err_kind);
}

pub fn peers_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    if !is_err_disconnected(error) {
        logger::log_if(ctx, "peers", error, err_kind);
    }
}

pub(crate) fn peers_log_always_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    if !is_err_disconnected(error) {
        logger::log_always_if(ctx, "peers", error, err_kind);
    }
}

pub(crate) fn peers_log_once_if(ctx: &Ctx, error: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    let error = error.as_log_err();
    if !is_err_disconnected(error) {
        logger::log_once_if(ctx, "peers", error, id, err_kind);
    }
}

pub fn bug_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_if(ctx, logger::Subsys::INTERNAL, error, err_kind);
}

pub(crate) fn healing_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_if(ctx, "healing", error, err_kind);
}

pub(crate) fn healing_log_event(ctx: &Ctx, message: &str, args: &[&dyn std::fmt::Display]) {
    logger::event(ctx, "healing", message, args);
}

pub(crate) fn healing_log_once_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_if(ctx, "healing", error, err_kind);
}

pub fn batch_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_if(ctx, "batch", error, err_kind);
}

pub(crate) fn batch_log_once_if(ctx: &Ctx, error: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_once_if(ctx, "batch", error, id, err_kind);
}

pub fn boot_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_if(ctx, logger::Subsys::BOOTSTRAP, error, err_kind);
}

pub fn boot_log_once_if(ctx: &Ctx, error: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    logger::subsys_log_once_if(ctx, logger::Subsys::BOOTSTRAP, error, id, err_kind);
}

pub fn dns_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_if(ctx, "dns", error, err_kind);
}

pub fn internal_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_if(ctx, logger::Subsys::INTERNAL, error, err_kind);
}

pub(crate) fn internal_log_once_if(ctx: &Ctx, error: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    logger::subsys_log_once_if(ctx, logger::Subsys::INTERNAL, error, id, err_kind);
}

pub(crate) fn transition_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_if(ctx, "transition", error, err_kind);
}

pub fn config_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_if(ctx, "config", error, err_kind);
}

pub fn config_log_once_if(ctx: &Ctx, error: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_once_if(ctx, "config", error, id, err_kind);
}

pub(crate) fn config_log_once_console_if(ctx: &Ctx, error: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_once_console_if(ctx, "config", error, id, err_kind);
}

pub fn scanner_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_if(ctx, "scanner", error, err_kind);
}

pub fn scanner_log_once_if(ctx: &Ctx, error: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_once_if(ctx, "scanner", error, id, err_kind);
}

pub(crate) fn ilm_log_once_if(ctx: &Ctx, error: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_once_if(ctx, "ilm", error, id, err_kind);
}

pub fn enc_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_if(ctx, logger::Subsys::ENCRYPTION, error, err_kind);
}

pub fn enc_log_once_if(ctx: &Ctx, error: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    logger::subsys_log_once_if(ctx, logger::Subsys::ENCRYPTION, error, id, err_kind);
}

pub fn storage_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_if(ctx, logger::Subsys::STORAGE, error, err_kind);
}

pub fn storage_log_always_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_always_if(ctx, logger::Subsys::STORAGE, error, err_kind);
}

pub fn storage_log_once_if(ctx: &Ctx, error: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    logger::subsys_log_once_if(ctx, logger::Subsys::STORAGE, error, id, err_kind);
}

pub(crate) fn decom_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_if(ctx, "decom", error, err_kind);
}

pub(crate) fn decom_log_once_if(ctx: &Ctx, error: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_once_if(ctx, "decom", error, id, err_kind);
}

pub(crate) fn decom_log_event(ctx: &Ctx, message: &str, args: &[&dyn std::fmt::Display]) {
    logger::event(ctx, "decom", message, args);
}

// etcdLogIf / etcdLogOnceIf live in crate s3lite-etcd (re-exported by cmd::etcd).

pub(crate) fn metrics_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_if(ctx, "metrics", error, err_kind);
}

pub fn s3_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_if(ctx, "s3", error, err_kind);
}

pub fn shutdown_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_if(ctx, "shutdown", error, err_kind);
}

pub fn sts_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_if(ctx, "sts", error, err_kind);
}

pub(crate) fn tier_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_if(ctx, "tier", error, err_kind);
}

pub fn kms_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    logger::log_if(ctx, "kms", error, err_kind);
}

