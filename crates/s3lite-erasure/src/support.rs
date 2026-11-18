//! Small helpers the engine stems used to take from sibling stems of the root `cmd` namespace (context test, the
//! subsystem log wrappers, error-list helpers). Crate-private; the stems find them through the private `use` lines of
//! [`crate::cmd`].
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use s3lite_logger::internal::logger::{self, Subsys};

/// contextCanceled returns whether a context is canceled.
pub(crate) fn context_canceled(ctx: &Ctx) -> bool {
    ctx.is_cancelled()
}

pub(crate) fn bug_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_if(ctx, Subsys::INTERNAL, error, err_kind);
}

pub(crate) fn boot_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_if(ctx, Subsys::BOOTSTRAP, error, err_kind);
}

/// IsErr returns whether given error is exact error.
pub(crate) fn is_err(err: &anyhow::Error, errs: &[&dyn s3lite_errkit::ErrMatch]) -> bool {
    errs.iter().any(|ignored| ignored.matches(err))
}

/// IsErrIgnored returns whether given error is ignored or not.
pub(crate) fn is_err_ignored(err: &anyhow::Error, ignored_errs: &[&dyn s3lite_errkit::ErrMatch]) -> bool {
    is_err(err, ignored_errs)
}
