//! Go `ctx.Err()`: the context here is a cancellation token.
use anyhow::anyhow;
use s3lite_service_core::prelude::Error;
use base64::Engine as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_ctx::Ctx;

pub fn context_error(ctx: &Ctx) -> Option<Error> {
    if ctx.is_cancelled() {
        Some(anyhow::Error::from(s3lite_ctx::CtxError::Canceled))
    } else {
        None
    }
}
