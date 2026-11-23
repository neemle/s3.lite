use crate::batch_ports::BatchSlots;
use crate::prelude::Result;
use crate::{
    AppState, BatchJobInfo, BatchJobInfoRef, BatchJobRequest, ObjectLayer, batch_unavailable,
};
use s3lite_ctx::Ctx;

/// The progress record of a run. It is shared by the workers of the run, so it lives on the heap until the run is dropped.
pub(super) struct OwnedProgress(pub(super) BatchJobInfoRef);

impl OwnedProgress {
pub(super) fn new(job: &BatchJobRequest) -> Self {
        let info = BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), start_time: job.started, ..Default::default() };
        OwnedProgress(BatchJobInfoRef(Box::into_raw(Box::new(info))))
    }

/// Loads the saved progress of the job and checks its submitter. Returns whether the job has to run.
    pub(super) async fn prepare(&self, ctx: &Ctx, api: &dyn ObjectLayer, job: &BatchJobRequest, app: &'static AppState) -> Result<bool> {
        let info = self.0.get();
        if let Err(error) = info.load_or_init(ctx, api, job).await {
            return Err(batch_unavailable("loading job progress", Some(error)).unwrap());
        }
        if info.complete {
            return Ok(false);
        }
        let (done, error) = info.start_authorized(app, ctx, api, job).await;
        if let Some(error) = error {
            return Err(error);
        }
        if done {
            return Ok(false);
        }
        info.reset_replication_attempt();
        app.batch.job_metrics().save(&job.id, info);
        Ok(true)
    }
}

impl Drop for OwnedProgress {
    fn drop(&mut self) {
        // SAFETY: the pointer comes from `Box::into_raw` in `OwnedProgress::new` and is freed only here.
        drop(unsafe { Box::from_raw(self.0.0) });
    }
}
