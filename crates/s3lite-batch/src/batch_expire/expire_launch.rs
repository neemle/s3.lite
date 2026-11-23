use crate::{AppState, BatchJobInfoRef, BatchJobRequest, ObjectLayer};
use std::sync::Arc;
use s3lite_ctx::Ctx;

/// What a run of an expire job takes from the job request when it starts.
pub(crate) struct ExpireLaunch<'a> {
    pub ctx: &'a Ctx,
    pub api: Arc<dyn ObjectLayer>,
    pub job: &'a BatchJobRequest,
    pub app: &'static AppState,
    pub info: BatchJobInfoRef,
}
