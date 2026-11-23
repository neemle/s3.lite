use crate::{AppState, BatchJobInfoRef, BatchJobRequest, ObjectLayer};
use std::sync::Arc;
use s3lite_ctx::Ctx;

/// What a run of a key rotation job starts with.
pub(super) struct RotateLaunch<'a> {
    pub(super) ctx: &'a Ctx,
    pub(super) api: Arc<dyn ObjectLayer>,
    pub(super) job: BatchJobRequest,
    pub(super) app: &'static AppState,
    pub(super) info: BatchJobInfoRef,
}
