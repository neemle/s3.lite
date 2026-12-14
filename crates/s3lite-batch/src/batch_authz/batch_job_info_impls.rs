use crate::batch_authz::BatchJobSubmitterPtr;
use crate::batch_ports::BatchSlots;
use crate::{
    AppState, AuthCtx, BatchJobInfo, BatchJobInfoRef, BatchJobRequest, BatchRun, ObjectLayer, batch_log_if,
    batch_unavailable, is_batch_job_unavailable,
};
use crate::prelude::Error;
use anyhow::anyhow;
use s3lite_ctx::Ctx;
use std::time::Duration;
use crate::batch_authz::constants::ERR_BATCH_JOB_SECTIONS;

impl BatchJobInfo {
// refuse ends the job for its submitter.
    pub fn refuse(&mut self, err: &Error) {
        if self.failure_reason.is_empty() {
            self.failure_reason = err.to_string();
        }
        self.complete = false;
        self.failed = true;
        self.paused_reason = String::new();
    }

pub fn refused(&self) -> bool {
        !self.failure_reason.is_empty()
    }

// Why the job must not start: the submitter is refused, the job does not define exactly one job type, or it names a
    // bucket of this server that the S3 front would refuse (a job may have been stored by a release that did not look).
    async fn submitter_error(app: &'static AppState, ctx: &Ctx, job: &BatchJobRequest) -> Option<Error> {
        let reqs = job.start_authz_requests();
        let refusal = job.submitter.authorize(AuthCtx::of(app), ctx, &reqs).await.err();
        refusal
            .or_else(|| (job.job_sections() != 1).then(|| (*ERR_BATCH_JOB_SECTIONS).clone().into()))
            .or_else(|| job.ensure_local_bucket_names().err())
    }

// The submitter is allowed: the job is no longer paused, and the report version is persisted before acting. Older
    // binaries must not resume an authorization-bearing job with server authority.
    async fn record_authorized(&mut self, ctx: &Ctx, api: &dyn ObjectLayer, job: &BatchJobRequest) -> (bool, Option<Error>) {
        self.paused_reason = String::new();
        if let Err(err) = self.update_after(ctx, api, Duration::ZERO, job).await {
            return (true, batch_unavailable("saving job progress", Some(err)));
        }
        (false, None)
    }

// startAuthorized checks the submitter of a job that is about to run. It
    // returns done for a job that must not run now: one refused before, which
    // stays refused, or one refused now, which is persisted as failed first.
    // An error that is not a decision leaves the job to a later start.
    pub async fn start_authorized(&mut self, app: &'static AppState, ctx: &Ctx, api: &dyn ObjectLayer, job: &BatchJobRequest) -> (bool, Option<Error>) {
        if !self.refused() {
            match Self::submitter_error(app, ctx, job).await {
                None => return self.record_authorized(ctx, api, job).await,
                Some(err) if is_batch_job_unavailable(&err) => {
                    let progress = BatchJobInfoRef::new(self.clone());
                    let paused = progress.save_paused(app, BatchRun { ctx, api, job }, err).await;
                    *self = progress.snapshot();
                    return (true, paused.err());
                }
                Some(err) => {
                    self.refuse(&err);
                    batch_log_if(ctx, anyhow!("batch job {} refused: {}", job.id, err), &[]);
                }
            }
        }
        app.batch.job_metrics().save(&job.id, self);
        if let Err(err) = self.update_after(ctx, api, Duration::ZERO, job).await {
            return (true, batch_unavailable("saving job refusal", Some(err)));
        }
        (true, None)
    }
}

#[cfg(test)]
#[path = "batch_job_info_impls_tests.rs"]
mod batch_job_info_impls_tests;
