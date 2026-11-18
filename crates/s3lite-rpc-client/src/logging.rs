//! The two log wrappers of `cmd::logging` the clients use (`bugLogIf`, `peersLogIf`).
#![warn(unused_must_use)]
use crate::internal::grid;
use crate::internal::logger;
use s3lite_ctx::Ctx;

fn is_err_disconnected(err: Option<&anyhow::Error>) -> bool {
    err.is_some_and(|err| logger::error_matches(err, &grid::err_disconnected()))
}

/// `bugLogIf`: an internal inconsistency (for example a peer without a grid host).
pub fn bug_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_if(ctx, logger::Subsys::INTERNAL, error, err_kind);
}

/// `peersLogIf`: logged unless the error is just a disconnected peer.
pub fn peers_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    let error = error.as_log_err();
    if !is_err_disconnected(error) {
        logger::log_if(ctx, "peers", error, err_kind);
    }
}
