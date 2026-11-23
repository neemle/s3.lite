use crate::internal::logger;
use s3lite_ctx::Ctx;

pub fn internal_log_if(ctx: &Ctx, error: impl logger::AsLogErr, err_kind: &[&str]) {
    logger::subsys_log_if(ctx, logger::Subsys::INTERNAL, error, err_kind);
}

pub fn internal_log_once_if(ctx: &Ctx, error: impl logger::AsLogErr, id: &str, err_kind: &[&str]) {
    logger::subsys_log_once_if(ctx, logger::Subsys::INTERNAL, error, id, err_kind);
}
