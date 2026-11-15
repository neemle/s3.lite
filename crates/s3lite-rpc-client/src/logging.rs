//! The two log wrappers of `cmd::logging` the clients use (`bugLogIf`, `peersLogIf`).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::internal::grid;
use crate::internal::logger;
use s3lite_ctx::Ctx;

fn isErrDisconnected(err: Option<&anyhow::Error>) -> bool {
    match err {
        Some(err) => logger::errors_Is(err, &grid::errDisconnected()),
        None => false,
    }
}

/// `bugLogIf`: an internal inconsistency (for example a peer without a grid host).
pub fn bugLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    logger::SubsysLogIf(ctx, logger::Subsys::INTERNAL, err, errKind);
}

/// `peersLogIf`: logged unless the error is just a disconnected peer.
pub fn peersLogIf(ctx: &Ctx, err: impl logger::AsLogErr, errKind: &[&str]) {
    let err = err.as_log_err();
    if !isErrDisconnected(err) {
        logger::LogIf(ctx, "peers", err, errKind);
    }
}
