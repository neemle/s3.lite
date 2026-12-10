use crate::batch_ports::BatchSlots;
use crate::prelude::{Error, Result};
use crate::{
    AppState, BATCH_JOB_METRIC_REPLICATION, BATCH_REPL_JOB_DEFAULT_RETRIES,
    BATCH_REPL_JOB_DEFAULT_RETRY_DELAY, BatchActor, BatchJobReplicateV1, BatchJobRequest,
    BatchJobInfoRef, BatchRun, GLOBAL_CONTEXT, ObjectInfo, ObjectLayer, SourceListing, SourceWalk, batch_log_if,
    batch_log_once_if, is_batch_job_authz_error, is_batch_job_unavailable,
};
use std::sync::Arc;
use std::time::Duration;
use anyhow::anyhow;
use crate::s3_client as s3c;
use s3lite_ctx::Ctx;
use crate::batch_handlers::replication_filter::ObjectFilter;
use crate::batch_handlers::replication_run::stop_fn::StopFn;
use crate::batch_handlers::replication_run::remote_endpoint::RemoteEndpoint;
use crate::batch_handlers::replication_run::replication_env::ReplicationEnv;
use crate::batch_handlers::replication_run::direction::Direction;
use crate::batch_handlers::replication_run::verdict::Verdict;
use crate::batch_handlers::replication_run::attempt_end::AttemptEnd;
use crate::batch_handlers::replication_run::owned_progress::load_progress;
use crate::batch_handlers::replication_run::dispatch::Dispatch;

/// One run of a replication job: the attempts that copy its objects, with the progress they report.
pub(crate) struct ReplicationRun {
    pub replication: Arc<BatchJobReplicateV1>,
    pub job: Arc<BatchJobRequest>,
    pub api: Arc<dyn ObjectLayer>,
    pub core: Arc<s3c::Core>,
    pub filter: Arc<ObjectFilter>,
    pub direction: Direction,
    pub(super) app: &'static AppState,
    pub(super) progress: BatchJobInfoRef,
    pub(super) retry_attempts: i64,
    pub(super) retry_delay: i64,
}

impl ReplicationRun {
/// Prepares the run of a job, resuming its saved progress. `None` when the job has nothing left to run.
    pub async fn begin(replication: &BatchJobReplicateV1, ctx: &Ctx, api: Arc<dyn ObjectLayer>, job: Arc<BatchJobRequest>, app: &'static AppState) -> Result<Option<Self>> {
        let Some(progress) = load_progress(ctx, &*api, &job, app).await? else {
            return Ok(None);
        };
        let retry = &replication.flags.retry;
        let (direction, remote) = if replication.remote_to_local() {
            (Direction::Pull, RemoteEndpoint::of_source(&replication.source))
        } else {
            (Direction::Push, RemoteEndpoint::of_target(&replication.target))
        };
        let core = Arc::new(replication.connect(remote, &app.repl, &job.id)?);
        Ok(Some(ReplicationRun {
            replication: Arc::new(replication.clone()),
            filter: Arc::new(ObjectFilter::new(&replication.flags.filter)),
            job,
            api,
            core,
            direction,
            app,
            progress,
            retry_attempts: if retry.attempts <= 0 { BATCH_REPL_JOB_DEFAULT_RETRIES } else { retry.attempts },
            retry_delay: if retry.delay <= 0 { BATCH_REPL_JOB_DEFAULT_RETRY_DELAY } else { retry.delay },
        }))
    }

/// Runs the attempts until one completes the job, or the retries are used up.
    pub async fn run(self: &Arc<Self>, ctx: &Ctx) -> Result<()> {
        for attempt in 1..=self.retry_attempts {
            let attempt_ctx = ctx.child();
            self.forget_locked_skips();
            let mut dispatch = Dispatch::new(self, &attempt_ctx, attempt)?;
            match self.direction {
                Direction::Pull => SourceListing::new(self, &attempt_ctx).feed(&mut dispatch).await,
                Direction::Push => SourceWalk::new(self, &attempt_ctx).feed(&mut dispatch).await,
            }
            dispatch.wait_for_workers().await;
            match self.finish_attempt(&attempt_ctx, attempt).await {
                AttemptEnd::Finished(result) => return result,
                AttemptEnd::Failed => self.pause_before_retry().await,
                AttemptEnd::Succeeded => break,
            }
        }
        Ok(())
    }

/// Logs an error of the run; a push logs each distinct error of a job site once.
    pub fn log(&self, ctx: &Ctx, error: Option<&Error>, site: &str) {
        match self.direction {
            Direction::Push => batch_log_once_if(ctx, error, &format!("{}{}", self.job.id, site), &[]),
            Direction::Pull => batch_log_if(ctx, error, &[]),
        }
    }

// Each attempt lists the source from the start and counts every locked collision again.
    fn forget_locked_skips(&self) {
        self.progress.write().versions_skipped_locked = 0;
    }

pub(super) fn stop_handler(&self, ctx: &Ctx) -> StopFn {
        let (ctx, progress) = (ctx.clone(), self.progress.clone());
        Arc::new(move |error: Error| {
            if is_batch_job_authz_error(&error) {
                progress.write().refuse(&error);
            }
            ctx.cancel_with_cause(Some(error));
        })
    }

/// Copies one object on a worker and records the outcome in the progress of the job.
    pub(super) async fn replicate_object(&self, ctx: &Ctx, object: &ObjectInfo, attempt: i64, stop: &StopFn) {
        let trace = self.app.batch.job_metrics().trace(self.app, BATCH_JOB_METRIC_REPLICATION, &self.job.id, attempt);
        let Err(error) = self.copy(ctx, object, attempt).await else {
            trace(object, None);
            self.record_object(ctx, object, true).await;
            return;
        };
        match self.direction.judge(ctx, &error) {
            Verdict::Stop => stop(error),
            Verdict::Ignore => {}
            Verdict::Skip => {
                trace(object, Some(&error));
                self.progress.write().count_skipped();
                self.app.batch.job_metrics().save(&self.job.id, &self.progress.read());
            }
            Verdict::Fail => {
                trace(object, Some(&error));
                self.log(ctx, Some(&error), "ReplicateToTarget");
                self.record_object(ctx, object, false).await;
            }
        }
    }

async fn copy(&self, ctx: &Ctx, object: &ObjectInfo, attempt: i64) -> Result<()> {
        let actor = BatchActor { app: self.app, sub: self.job.submitter.as_ref().unwrap() };
        let env = ReplicationEnv { ctx, api: &*self.api, core: &self.core, actor };
        match self.direction {
            Direction::Pull => self.replication.replicate_from_source(&env, object).await,
            Direction::Push => self.replication.replicate_to_target(&env, object, attempt > 1).await,
        }
    }

async fn record_object(&self, ctx: &Ctx, object: &ObjectInfo, success: bool) {
        let bucket = self.direction.tracked_bucket(&self.replication);
        self.progress.write().track_current_bucket_object(bucket, object, success);
        // persist in-memory state to disk after every 10secs.
        self.persist(ctx, Duration::from_secs(10), "updateAfter2").await;
        let wait = self.app.batch.batch_config.read().replication_wait();
        if wait > Duration::ZERO {
            tokio::time::sleep(wait).await;
        }
    }

/// Publishes the progress to the metrics and saves it to disk unless it was saved less than `throttle` ago.
    async fn persist(&self, ctx: &Ctx, throttle: Duration, site: &str) {
        self.app.batch.job_metrics().save(&self.job.id, &self.progress.read());
        let saved = self.progress.update_after(ctx, &*self.api, throttle, &self.job).await;
        self.log(ctx, saved.err().as_ref(), site);
    }

async fn notify(&self, ctx: &Ctx) {
        if let Err(error) = self.replication.notify(&self.app.repl, ctx, &self.progress.snapshot()).await {
            self.log(ctx, Some(&anyhow!("unable to notify {error}")), "notify");
        }
    }

/// Settles the attempt after its workers are done: a refused, canceled or failed attempt ends the run or is retried.
    async fn finish_attempt(&self, ctx: &Ctx, attempt: i64) -> AttemptEnd {
        if self.progress.read().refused() {
            ctx.cancel_with_cause(None);
            self.persist(&GLOBAL_CONTEXT, Duration::ZERO, "updateAfter3").await;
            self.notify(&GLOBAL_CONTEXT).await;
            return AttemptEnd::Finished(Ok(()));
        }
        if let Some(cause) = ctx.cause_err() {
            ctx.cancel_with_cause(None);
            if !is_batch_job_unavailable(&cause) {
                return AttemptEnd::Finished(Err(cause));
            }
            self.progress.write().reset_replication_attempt();
            let run = BatchRun { ctx, api: &*self.api, job: &self.job };
            return AttemptEnd::Finished(self.progress.save_paused(self.app, run, cause).await);
        }
        let failed = self.close_attempt(attempt);
        self.persist(ctx, Duration::ZERO, "updateAfter3").await;
        self.notify(ctx).await;
        ctx.cancel_with_cause(None);
        if !failed {
            return AttemptEnd::Succeeded;
        }
        self.progress.write().reset_replication_attempt();
        AttemptEnd::Failed
    }

    fn close_attempt(&self, attempt: i64) -> bool {
        let mut info = self.progress.write();
        info.retry_attempts = attempt;
        info.complete = info.objects_failed == 0 && info.delete_markers_failed == 0;
        info.failed = !info.complete;
        info.failed
    }

async fn pause_before_retry(&self) {
        let delay = self.retry_delay as f64;
        let jitter = rand::random::<f64>();
        tokio::time::sleep(Duration::from_nanos((delay + jitter * delay) as u64)).await;
    }
}

#[cfg(test)]
#[path = "replication_run_tests.rs"]
mod replication_run_tests;
