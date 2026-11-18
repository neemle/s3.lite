//! Crate-private helpers the stems used to get from sibling stems of the root `cmd` (`logging`, `common_main`,
//! `admin_handler_utils`): the two subsystem log wrappers, and `contextCanceled`.
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use s3lite_logger::internal::logger::{self, Subsys};

pub(crate) fn bug_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_if(ctx, Subsys::INTERNAL, error, err_kind);
}

pub(crate) fn internal_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_if(ctx, Subsys::INTERNAL, error, err_kind);
}

/// contextCanceled returns whether a context is canceled.
pub(crate) fn context_canceled(ctx: &Ctx) -> bool {
    ctx.is_cancelled()
}

