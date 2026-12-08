use crate::batch_ports::BatchSlots;
use crate::prelude::Result;
use crate::{
    AppState, BatchJobInfo, BatchJobInfoRef, BatchJobRequest, ObjectLayer, batch_unavailable,
};
use s3lite_ctx::Ctx;

pub(super) fn new_progress(job: &BatchJobRequest) -> BatchJobInfo {
    BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), start_time: job.started, ..Default::default() }
}

pub(super) async fn load_progress(ctx: &Ctx, api: &dyn ObjectLayer, job: &BatchJobRequest, app: &'static AppState) -> Result<Option<BatchJobInfoRef>> {
    let mut info = new_progress(job);
    if let Err(error) = info.load_or_init(ctx, api, job).await {
        return Err(batch_unavailable("loading job progress", Some(error)).unwrap());
    }
    if info.complete {
        return Ok(None);
    }
    let (done, error) = info.start_authorized(app, ctx, api, job).await;
    if let Some(error) = error {
        return Err(error);
    }
    if done {
        return Ok(None);
    }
    info.reset_replication_attempt();
    app.batch.job_metrics().save(&job.id, &info);
    Ok(Some(BatchJobInfoRef::new(info)))
}
