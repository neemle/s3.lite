//! Go `ctx.Err()`: the context here is a cancellation token.
use anyhow::anyhow;
use s3lite_service_core::prelude::Error;
use s3lite_service_core::prelude::Engine as _;
use s3lite_ctx::Ctx;

pub fn context_error(ctx: &Ctx) -> Option<Error> {
    if ctx.is_cancelled() {
        Some(anyhow::Error::from(s3lite_ctx::CtxError::Canceled))
    } else {
        None
    }
}
