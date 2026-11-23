use crate::batch_ports::BatchSlots;
use s3lite_service_core::internal::crypto::Type;
use crate::prelude::{Error, Result};
use crate::{
    AppState, AuditLogOptions, BATCH_JOB_METRIC_KEY_ROTATION, BatchActor, BatchCounts,
    BatchJobInfoRef, BatchJobRequest, BatchProgress, BatchRun, BucketPrefix, FileInfo,
    GLOBAL_CONTEXT, ItemOrErr, ObjectInfo, ObjectLayer, WalkOptions, audit_log_internal,
    batch_listing_error, batch_log_if, batch_resume_after, is_batch_job_stopped,
    is_batch_job_unavailable, is_err_object_locked, new_batch_progress,
};
use std::sync::Arc;
use std::time::Duration;
use anyhow::anyhow;
use s3lite_ctx::Ctx;
use crate::internal::crypto;
use crate::pkg::{env, workers};
use tokio::sync::mpsc;
use crate::batch_rotate::constants::{BATCH_KEY_ROTATE_JOB_DEFAULT_RETRIES, BATCH_KEY_ROTATE_JOB_DEFAULT_RETRY_DELAY};
use crate::batch_rotate::batch_rotate::moving_as_unavailable;
use crate::batch_rotate::batch_job_key_rotate_v1::BatchJobKeyRotateV1;
use crate::batch_rotate::rotate_launch::RotateLaunch;
use crate::batch_rotate::rotate_attempt::RotateAttempt;

/// One run of a key rotation job: the state its walk and its rotation workers share.
pub(super) struct RotateRun {
    pub(super) rotate: Arc<BatchJobKeyRotateV1>,
    pub(super) ctx: Ctx,
    pub(super) api: Arc<dyn ObjectLayer>,
    pub(super) job: Arc<BatchJobRequest>,
    pub(super) info: BatchJobInfoRef,
    pub(super) app: &'static AppState,
    pub(super) workers: workers::Workers,
    pub(super) progress: BatchProgress,
    pub(super) retry_attempts: i64,
    /// The least delay between two attempts, in nanoseconds.
    pub(super) delay_ns: i64,
    /// The cursor of an earlier run: the keys up to it are done.
    pub(super) resume_after: String,
}

impl RotateRun {
pub(super) fn new(rotate: &BatchJobKeyRotateV1, launch: RotateLaunch<'_>) -> Result<RotateRun> {
        let RotateLaunch { ctx, api, job, app, info } = launch;
        let retry = &job.key_rotate.as_ref().unwrap().flags.retry;
        let retry_attempts = if retry.attempts <= 0 { BATCH_KEY_ROTATE_JOB_DEFAULT_RETRIES } else { retry.attempts };
        let delay_ns = if retry.delay <= 0 { BATCH_KEY_ROTATE_JOB_DEFAULT_RETRY_DELAY } else { retry.delay };
        let worker_count: i64 = env::get_value("_S3LITE_BATCH_KEYROTATION_WORKERS", &(std::thread::available_parallelism().map_or(1, std::num::NonZero::get) / 2).to_string()).parse::<i64>()?;
        // invalid worker size.
        let workers = workers::new(worker_count)?;
        Ok(RotateRun {
            rotate: Arc::new(rotate.clone()),
            ctx: ctx.child(),
            api,
            job: Arc::new(job),
            info,
            app,
            workers,
            progress: new_batch_progress(info.0, rotate.bucket.clone()),
            retry_attempts,
            delay_ns,
            resume_after: info.get().object.clone(),
        })
    }

/// Walks the bucket, rotates the objects that the filter selects and settles the state of the job.
    pub(super) async fn execute(self: &Arc<Self>) -> Result<()> {
        let (results_tx, mut results) = mpsc::channel::<ItemOrErr<ObjectInfo>>(100);
        let filter = self.rotate.flags.filter.clone();
        let options = WalkOptions { marker: self.resume_after.clone(), filter: Some(Arc::new(move |info: FileInfo| filter.selects(&info))), ..Default::default() };
        if let Err(error) = self.api.walk(&self.ctx, BucketPrefix::new(&self.rotate.bucket, &self.rotate.prefix), results_tx, options).await {
            return self.listing_failed(error).await;
        }
        let walk_failed = self.schedule_results(&mut results).await;
        self.workers.wait().await;
        let cause = self.ctx.cause_err();
        if !walk_failed && cause.is_none() {
            // The walk ended: its last key is done.
            self.progress.finish();
        }
        self.settle(cause, walk_failed).await
    }

async fn listing_failed(&self, error: Error) -> Result<()> {
        let cause = batch_listing_error(error).unwrap();
        if is_batch_job_unavailable(&cause) {
            return self.save_paused(cause).await;
        }
        Err(cause)
    }

async fn save_paused(&self, cause: Error) -> Result<()> {
        self.info.get().save_paused(self.app, BatchRun { ctx: &self.ctx, api: &*self.api, job: &self.job }, cause).await
    }

/// Rotates the objects of the walk; returns whether the listing failed.
    async fn schedule_results(self: &Arc<Self>, results: &mut mpsc::Receiver<ItemOrErr<ObjectInfo>>) -> bool {
        let mut walk_failed = false;
        while let Some(result) = results.recv().await {
            if self.ctx.is_cancelled() {
                // Refused or canceled: schedule nothing more.
                continue;
            }
            if let Some(error) = result.err {
                walk_failed = true;
                batch_log_if(&self.ctx, Some(&error), &[]);
                self.ctx.cancel_with_cause(batch_listing_error(error));
            } else {
                self.schedule(result.item).await;
            }
        }
        walk_failed
    }

async fn schedule(self: &Arc<Self>, object: ObjectInfo) {
        if !batch_resume_after(&self.resume_after, &object.name) {
            // Completed by the run that set the cursor.
            return;
        }
        // neither sse-s3 nor sse-kms disallowed
        if !crypto::S3KMS.is_encrypted(&object.user_defined) && !crypto::S3.is_encrypted(&object.user_defined) {
            return;
        }
        let sequence = self.progress.begin();
        self.workers.take().await;
        tokio::spawn(self.clone().rotate_object(object, sequence));
    }

/// Rotates one object on a worker, which it gives back at the end.
    async fn rotate_object(self: Arc<Self>, object: ObjectInfo, sequence: u64) {
        if let Some(counts) = self.rotate_with_retries(&object).await {
            self.record_done(&object, sequence, counts).await;
        }
        self.workers.give();
    }

/// The counts of the object once it is done, or `None` when it is not: the job is stopped or its run ended.
    async fn rotate_with_retries(&self, object: &ObjectInfo) -> Option<BatchCounts> {
        let mut attempt = 1;
        loop {
            match self.rotate_attempt(object, attempt).await {
                RotateAttempt::Rotated => return Some(BatchCounts { objects: 1, ..Default::default() }),
                RotateAttempt::Locked => return Some(BatchCounts { versions_skipped: 1, ..Default::default() }),
                RotateAttempt::Abandoned => return None,
                RotateAttempt::Failed(error) if attempt >= self.retry_attempts => {
                    self.audit_failure(object, &error);
                    return Some(BatchCounts { objects_failed: 1, ..Default::default() });
                }
                RotateAttempt::Failed(_) => {
                    self.pause_before_retry().await;
                    attempt += 1;
                }
            }
        }
    }

async fn rotate_attempt(&self, object: &ObjectInfo, attempt: i64) -> RotateAttempt {
        let trace_done = self.app.batch.job_metrics().trace(self.app, BATCH_JOB_METRIC_KEY_ROTATION, &self.job.id, attempt);
        let actor = BatchActor { app: self.app, sub: self.job.submitter.as_ref().unwrap() };
        let outcome = self.rotate.key_rotate(&self.ctx, &*self.api, object.clone(), actor).await.map_err(moving_as_unavailable);
        trace_done(object, outcome.as_ref().err());
        match outcome {
            Ok(()) => RotateAttempt::Rotated,
            Err(error) => self.after_failure(error),
        }
    }

fn after_failure(&self, error: Error) -> RotateAttempt {
        if is_batch_job_stopped(&error) {
            self.refuse(error);
            return RotateAttempt::Abandoned;
        }
        if is_err_object_locked(&error) {
            return RotateAttempt::Locked;
        }
        if self.ctx.err().is_some() {
            // Not done; a later run rotates it.
            return RotateAttempt::Abandoned;
        }
        batch_log_if(&self.ctx, Some(&error), &[]);
        RotateAttempt::Failed(error)
    }

/// Ends the job for its submitter: records why before stopping.
    fn refuse(&self, error: Error) {
        if is_batch_job_unavailable(&error) {
            self.info.get().pause(&error);
        } else {
            self.info.get().refuse(&error);
        }
        self.ctx.cancel_with_cause(Some(error));
    }

async fn pause_before_retry(&self) {
        if self.delay_ns > 0 {
            let delay = self.delay_ns as f64;
            tokio::time::sleep(Duration::from_nanos((delay + rand::random::<f64>() * delay) as u64)).await;
        }
    }

fn audit_failure(&self, object: &ObjectInfo, error: &Error) {
        let audit_options = AuditLogOptions {
            event: "KeyRotate".to_string(),
            api_name: "StartBatchJob".to_string(),
            bucket: object.bucket.clone(),
            object: object.name.clone(),
            version_id: object.version_id.clone(),
            error: error.to_string(),
            ..Default::default()
        };
        audit_log_internal(self.app.host_ports(), &self.ctx, audit_options);
    }

/// Records the object as done, saves the progress and waits as long as the configuration asks for.
    async fn record_done(&self, object: &ObjectInfo, sequence: u64, counts: BatchCounts) {
        self.progress.done(sequence, object.name.clone(), counts);
        self.app.batch.job_metrics().save(&self.job.id, self.info.get());
        // persist in-memory state to disk after every 10secs.
        if let Err(error) = self.info.get().update_after(&self.ctx, &*self.api, Duration::from_secs(10), &self.job).await {
            batch_log_if(&self.ctx, Some(&error), &[]);
        }
        let wait = self.app.batch.batch_config.read().key_rotation_wait();
        if wait > Duration::from_secs(0) {
            tokio::time::sleep(wait).await;
        }
    }

/// Records how the run ended: stopped before the end of the walk, or complete.
    async fn settle(&self, cause: Option<Error>, walk_failed: bool) -> Result<()> {
        let refused = self.info.get().refused();
        if let Some(cause) = cause
            && !refused
        {
            return self.stop_early(cause).await;
        }
        if !refused {
            self.mark_outcome(walk_failed);
        }
        self.app.batch.job_metrics().save(&self.job.id, self.info.get());
        // persist in-memory state to disk.
        self.persist().await;
        if let Err(error) = self.rotate.notify(&self.app.repl, &GLOBAL_CONTEXT, self.info.get()).await {
            batch_log_if(&self.ctx, Some(&anyhow!("unable to notify {error}")), &[]);
        }
        Ok(())
    }

/// Settles a run that stopped before the end of the walk, for `cause`.
    async fn stop_early(&self, cause: Error) -> Result<()> {
        if is_batch_job_unavailable(&cause) {
            return self.save_paused(cause).await;
        }
        // Stopped before the end: keep the work after the cursor pending.
        self.app.batch.job_metrics().save(&self.job.id, self.info.get());
        self.persist().await;
        Err(cause)
    }

fn mark_outcome(&self, walk_failed: bool) {
        let info = self.info.get();
        let guard = info.mu.write();
        info.complete = !walk_failed && info.objects_failed == 0;
        info.failed = walk_failed || info.objects_failed > 0;
        drop(guard);
    }

async fn persist(&self) {
        if let Err(error) = self.info.get().update_after(&GLOBAL_CONTEXT, &*self.api, Duration::from_secs(0), &self.job).await {
            batch_log_if(&self.ctx, Some(&error), &[]);
        }
    }
}
