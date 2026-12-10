use crate::batch_handlers::batch_job_info_impls::save_report;
use crate::prelude::{Error, Result};
use crate::{
    AppState, BatchJobInfo, BatchJobInfoRef, BatchJobRequest, BatchRun, ObjectLayer, batch_unavailable,
};
use anyhow::anyhow;
use crate::batch_ports::BatchSlots;
use parking_lot::{RwLock, RwLockReadGuard, RwLockWriteGuard};
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::Duration;

impl BatchJobInfoRef {
    pub fn new(info: BatchJobInfo) -> Self {
        BatchJobInfoRef(Arc::new(RwLock::new(info)))
    }

    pub fn read(&self) -> RwLockReadGuard<'_, BatchJobInfo> {
        self.0.read()
    }

    pub fn write(&self) -> RwLockWriteGuard<'_, BatchJobInfo> {
        self.0.write()
    }

    pub fn snapshot(&self) -> BatchJobInfo {
        self.read().clone()
    }

    pub async fn update_after(&self, ctx: &Ctx, api: &dyn ObjectLayer, duration: Duration, job: &BatchJobRequest) -> Result<()> {
        let report = self.write().due_report(duration, job)?;
        save_report(ctx, api, report).await
    }

    pub async fn save_paused(&self, app: &AppState, run: BatchRun<'_>, err: Error) -> Result<()> {
        self.write().pause(&err);
        app.batch.job_metrics().save(&run.job.id, &self.read());
        let save_ctx = run.ctx.without_cancel().with_timeout(Duration::from_secs(30));
        let saved = self.update_after(&save_ctx, run.api, Duration::ZERO, run.job).await;
        save_ctx.cancel();
        if let Err(save_err) = saved {
            // errors.Join(err, saveErr)
            let joined = anyhow!("{err}\n{save_err}");
            return Err(batch_unavailable("saving paused job", Some(joined)).unwrap());
        }
        Err(err)
    }
}

#[cfg(test)]
#[path = "batch_job_info_ref_impls_tests.rs"]
mod batch_job_info_ref_impls_tests;
