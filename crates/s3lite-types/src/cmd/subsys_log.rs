//! The four subsystem log wrappers the type stems call (`cmd::logging` of the root has the same names for the rest of the
//! server); each is one `SubsysLogIf` / `SubsysLogOnceIf` call of s3lite-logger (R7). Crate-private.
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use s3lite_logger::internal::logger::{self, Subsys};

pub(crate) fn storage_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_if(ctx, Subsys::STORAGE, error, err_kind);
}

pub(crate) fn internal_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_if(ctx, Subsys::INTERNAL, error, err_kind);
}

pub(crate) fn enc_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_if(ctx, Subsys::ENCRYPTION, error, err_kind);
}

pub(crate) fn boot_log_once_if(ctx: &Ctx, error: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    logger::subsys_log_once_if(ctx, Subsys::BOOTSTRAP, error, id, err_kind);
}
