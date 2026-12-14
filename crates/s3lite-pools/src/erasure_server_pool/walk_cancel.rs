use crate::prelude::*;
use s3lite_ctx::Ctx;

// WalkCancel ends a walk, with the first error as the cause.
pub(super) struct WalkCancel {
    pub(super) ctx: Ctx,
    pub(super) cause: parking_lot::Mutex<Option<s3lite_errkit::Shared>>,
}

impl WalkCancel {
pub(super) fn cancel(&self, err: Option<Error>) {
        if let Some(err) = err {
            self.cause.lock().get_or_insert_with(|| s3lite_errkit::Shared::new(err));
        }
        self.ctx.cancel();
    }

// context.Cause(ctx)
    pub(super) fn cause(&self) -> Error {
        match self.cause.lock().as_ref() {
            Some(err) => err.error(),
            None => anyhow::Error::from(s3lite_ctx::CtxError::Canceled),
        }
    }

// The error that stopped the walk, else why its context ended; None while it runs.
    pub(super) fn ended_by(&self) -> Option<Error> {
        let reason = self.ctx.err()?;
        Some(self.cause.lock().as_ref().map_or_else(|| anyhow::Error::from(reason), s3lite_errkit::Shared::error))
    }
}
