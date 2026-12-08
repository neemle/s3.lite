use crate::batch_authz::BatchJobSubmitterPtr;
use crate::batch_ports::BatchSlots;
use crate::prelude::{Error, Result};
use crate::{
    AppState, AuthCtx, BATCH_JOB_METRIC_EXPIRE, BatchCounts, BatchJobInfoRef,
    BatchJobPrincipal, BatchJobRequest, BatchProgress, DeleteAllMatch, DeleteAllResult,
    ObjTraceInfoer, ObjectLayer, ObjectOptions, batch_log_if,
    encode_dir_object, is_batch_job_stopped, is_batch_job_unavailable, is_err_object_not_found,
    is_err_version_not_found, new_batch_progress,
};
use std::sync::Arc;
use anyhow::anyhow;
use std::time::Duration;
use s3lite_ctx::Ctx;
use crate::batch_workers::host_default_worker_count;
use crate::pkg::{env, workers};
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::mpsc;
use crate::internal::bucket::versioning;
use crate::batch_expire::parse_tag::is_err_object_locked;
use crate::batch_expire::constants::{BATCH_EXPIRE_JOB_DEFAULT_RETRIES, BATCH_EXPIRE_JOB_DEFAULT_RETRY_DELAY};
use crate::batch_expire::batch_job_expire::BatchJobExpire;
use crate::batch_expire::expire_obj_info::ExpireObjInfo;
use crate::batch_expire::expire_authorizer::ExpireAuthorizer;
use crate::batch_expire::purged_counts::PurgedCounts;
use crate::batch_expire::purge_step::PurgeStep;
use crate::batch_expire::expire_launch::ExpireLaunch;

/// One run of an expire job: the state its walk, its saver and its expire workers share.
pub(crate) struct ExpireRun {
    pub expire: Arc<BatchJobExpire>,
    pub ctx: Ctx,
    pub api: Arc<dyn ObjectLayer>,
    pub job: Arc<BatchJobRequest>,
    pub info: BatchJobInfoRef,
    pub app: &'static AppState,
    pub workers: workers::Workers,
    pub worker_count: usize,
    /// The cursor of an earlier run: the keys up to it are done.
    pub resume_after: String,
    /// Whether the walk reached its end, so that its last key is known to be complete.
    pub walk_done: AtomicBool,
    pub(super) versioning: versioning::Versioning,
    pub(super) retry_attempts: i64,
    pub(super) delay: Duration,
    /// How long one save of the state of the job may take.
    pub(super) persist_limit: Duration,
}

impl ExpireRun {
pub async fn new(expire: &BatchJobExpire, launch: ExpireLaunch<'_>) -> Result<ExpireRun> {
        let ExpireLaunch { ctx, api, job, app, info } = launch;
        let worker_count: usize = env::get_value("_S3LITE_BATCH_EXPIRATION_WORKERS", &host_default_worker_count().to_string()).parse::<usize>()?;
        let workers = workers::new(worker_count)?;
        let retry = &job.expire.as_ref().unwrap().retry;
        let retry_attempts = if retry.attempts <= 0 { BATCH_EXPIRE_JOB_DEFAULT_RETRIES } else { retry.attempts };
        let delay = if retry.delay <= 0 { BATCH_EXPIRE_JOB_DEFAULT_RETRY_DELAY } else { Duration::from_nanos(retry.delay as u64) };
        let versioning = app.buckets.bucket_versioning_sys.get_value(&expire.bucket).await.unwrap_or_default();
        let resume_after = info.read().object.clone();
        Ok(ExpireRun {
            expire: Arc::new(expire.clone()),
            ctx: ctx.child(),
            api,
            job: Arc::new(job.clone()),
            info,
            app,
            workers,
            worker_count,
            resume_after,
            walk_done: AtomicBool::new(false),
            versioning,
            retry_attempts,
            delay,
            persist_limit: Duration::from_secs(env::get_value("_S3LITE_BATCH_PERSIST_TIMEOUT_SECS", "30").parse().unwrap_or(30)),
        })
    }

/// Ends the job for its submitter: records why before stopping.
    pub fn refuse(&self, error: Error) {
        if is_batch_job_unavailable(&error) {
            self.info.write().pause(&error);
        } else {
            self.info.write().refuse(&error);
        }
        self.ctx.cancel_with_cause(Some(error));
    }

pub(super) fn ensure_running(&self) -> Result<()> {
        if self.ctx.is_cancelled() {
            return Err(anyhow!("context canceled"));
        }
        Ok(())
    }

pub(super) fn trace_attempt(&self, attempt: i64) -> Box<dyn Fn(&dyn ObjTraceInfoer, Option<&Error>) + Send + Sync> {
        self.app.batch.job_metrics().trace(self.app, BATCH_JOB_METRIC_EXPIRE, &self.job.id, attempt)
    }

pub(super) async fn principal(&self) -> Result<BatchJobPrincipal> {
        self.job.submitter.principal(AuthCtx::of(self.app), &self.ctx).await
    }

// batchObjsForDelete expires the batches of the walk. Once the batches end, walk_done
    // reports whether the walk reached its end: only then is its last key known to be complete.
    pub(crate) async fn expire_batches(self: Arc<Self>, mut batches: mpsc::Receiver<Vec<ExpireObjInfo>>) {
        let progress = Arc::new(new_batch_progress(self.info.clone(), self.expire.bucket.clone()));
        while let Some(batch) = batches.recv().await {
            if self.ctx.is_cancelled() {
                break;
            }
            let sequence = progress.begin();
            self.wait_between_batches(sequence).await;
            self.workers.take().await;
            tokio::spawn(self.clone().expire_batch(batch, progress.clone(), sequence));
        }
        self.workers.wait().await;
        if self.walk_done.load(Ordering::SeqCst) {
            progress.finish();
        }
    }

pub(super) async fn wait_between_batches(&self, sequence: u64) {
        if sequence == 0 {
            return;
        }
        let wait = self.app.batch.batch_config.read().expiration_wait();
        if wait > Duration::ZERO {
            tokio::time::sleep(wait).await;
        }
    }

/// Expires the entries of one batch on a worker, which it gives back at the end.
    pub(super) async fn expire_batch(self: Arc<Self>, batch: Vec<ExpireObjInfo>, progress: Arc<BatchProgress>, sequence: u64) {
        let mut counts = BatchCounts::default();
        match self.expire_entries(&batch, &mut counts).await {
            Ok(()) => progress.done(sequence, batch.last().map(|last| last.name.clone()).unwrap_or_default(), counts),
            // The batch is not done; a later run does it again.
            Err(error) if is_batch_job_stopped(&error) => self.refuse(error),
            Err(_) => {}
        }
        self.app.batch.job_metrics().save(&self.job.id, &self.info.read());
        self.workers.give();
    }

pub(super) async fn expire_entries(&self, batch: &[ExpireObjInfo], counts: &mut BatchCounts) -> Result<()> {
        for entry in batch {
            if entry.expire_all {
                self.expire_all_versions(entry, counts).await?;
            } else {
                self.expire_versions(entry, counts).await?;
            }
        }
        Ok(())
    }

// expireVersion deletes one version that is older than the versions the rule
    // retains, under the object's write lock (see ExpireAuthorizer).
    pub(super) async fn expire_version(&self, entry: &ExpireObjInfo) -> Result<()> {
        let principal = self.principal().await?;
        // (The walk names every version, the null one too: an empty ID would add a delete marker instead.)
        let version_id = entry.version_id.clone();
        let mut options = ObjectOptions {
            version_id: version_id.clone(),
            versioned: self.versioning.prefix_enabled(&entry.name),
            version_suspended: self.versioning.suspended(),
            ..Default::default()
        };
        let authorizer = ExpireAuthorizer { expire: self.expire.clone(), principal, ctx: self.ctx.clone(), name: entry.name.clone() };
        options.set_eval_retention_bypass_fn(authorizer.into_delete_check(version_id));
        ObjectLayer::delete_object(&self.api, &self.ctx, &self.expire.bucket, &entry.name, options).await?;
        Ok(())
    }

// expireVersions deletes the versions of one batch entry and records the
    // outcome in counts. It returns an error that ends the job.
    pub(super) async fn expire_versions(&self, entry: &ExpireObjInfo, counts: &mut BatchCounts) -> Result<()> {
        for attempt in 1..=self.retry_attempts {
            self.ensure_running()?;
            if self.try_expire_version(entry, attempt, counts).await? {
                return Ok(());
            }
            if attempt < self.retry_attempts {
                tokio::time::sleep(self.delay).await;
            }
        }
        counts.version_failed(entry.delete_marker);
        Ok(())
    }

/// Ok(true) when the version needs no further attempt: it is expired, left in place or already gone.
    pub(super) async fn try_expire_version(&self, entry: &ExpireObjInfo, attempt: i64, counts: &mut BatchCounts) -> Result<bool> {
        let trace_done = self.trace_attempt(attempt);
        let result = self.expire_version(entry).await;
        trace_done(entry, result.as_ref().err());
        let Err(error) = result else {
            let marker = i64::from(entry.delete_marker);
            self.info.write().count_removed(&self.expire.bucket, 1 - marker, marker);
            return Ok(true);
        };
        if is_batch_job_stopped(&error) {
            return Err(error);
        }
        if is_err_object_locked(&error) {
            // Left in place, not retried and not a failure.
            counts.versions_skipped += 1;
            return Ok(true);
        }
        // Removed concurrently.
        if is_err_version_not_found(&error) || is_err_object_not_found(&error) {
            return Ok(true);
        }
        batch_log_if(&self.ctx, anyhow!("Failed to expire {}/{} versionID={} due to {} (attempts={})", self.expire.bucket, entry.name, entry.version_id, error, attempt), &[]);
        Ok(false)
    }

// expireAllVersions purges every version of a key whose rule retains none,
    // with the purge of exactly that key (erasureServerPools.deleteAllVersions),
    // while the version the walk matched is still its latest. Under its lock,
    // before it deletes anything, the purge refuses the key when a version is
    // transitioned or Object Lock protects one, and has every write it would
    // delete, each copy and each revision a drive holds, authorized for the
    // submitter, with the version ID and tags it has then.
    //
    // What the purge removed is counted at once; a refused key is counted in counts
    // as refused, and the versions a failed purge left in counts as failures. A
    // failed purge is retried up to retryAttempts times, each time with the
    // version the walk matched; a purge that stopped at its budget after
    // removing versions continues without spending an attempt. A key whose
    // latest version changed since the walk is not expired. It returns an error
    // that ends the job: an authorization failure or the end of ctx.
    pub(super) async fn expire_all_versions(&self, entry: &ExpireObjInfo, counts: &mut BatchCounts) -> Result<()> {
        let mut purged = PurgedCounts::default();
        let mut attempt = 1;
        while attempt <= self.retry_attempts {
            self.ensure_running()?;
            match self.try_purge(entry, attempt, &mut purged, counts).await? {
                PurgeStep::Done => return Ok(()),
                PurgeStep::Progress => continue,
                PurgeStep::Retry => attempt += 1,
            }
        }
        counts.expire_all_failed(entry, purged);
        Ok(())
    }

/// One attempt to purge all versions of the key of `entry`: what it removed is added to `purged`.
    pub(super) async fn try_purge(&self, entry: &ExpireObjInfo, attempt: i64, purged: &mut PurgedCounts, counts: &mut BatchCounts) -> Result<PurgeStep> {
        let trace_done = self.trace_attempt(attempt);
        let outcome = Arc::new(parking_lot::Mutex::new(DeleteAllResult::default()));
        let result = self.purge_all_versions(entry, outcome.clone()).await;
        let outcome = outcome.lock().clone();
        // Removed versions are gone for any later run: count them now.
        if outcome.removed > 0 {
            let (objects, markers) = ((outcome.removed - outcome.markers) as i64, outcome.markers as i64);
            self.info.write().count_removed(&self.expire.bucket, objects, markers);
            purged.objects += objects;
            purged.markers += markers;
        }
        trace_done(entry, result.as_ref().err());
        let Err(error) = result else {
            return Ok(PurgeStep::Done);
        };
        if is_batch_job_stopped(&error) {
            return Err(error);
        }
        match PurgeStep::after_failure(&error, outcome.removed > 0, counts) {
            PurgeStep::Retry => {
                self.ensure_running()?;
                batch_log_if(&self.ctx, anyhow!("Failed to expire {}/{} due to {} (attempts={})", entry.bucket, entry.name, error, attempt), &[]);
                Ok(PurgeStep::Retry)
            }
            step => Ok(step),
        }
    }

pub(super) async fn purge_all_versions(&self, entry: &ExpireObjInfo, outcome: Arc<parking_lot::Mutex<DeleteAllResult>>) -> Result<()> {
        let principal = self.principal().await?;
        let latest = DeleteAllMatch { version_id: entry.version_id.clone(), mod_time: entry.mod_time, ..Default::default() };
        let authorizer = ExpireAuthorizer { expire: self.expire.clone(), principal, ctx: self.ctx.clone(), name: entry.name.clone() };
        let options = ObjectOptions {
            delete_all_versions: true,
            delete_all_latest: Some(Arc::new(latest)),
            delete_all_result: Some(outcome),
            delete_all_authorize: Some(authorizer.into_purge_check()),
            ..Default::default()
        };
        ObjectLayer::delete_object(&self.api, &self.ctx, &entry.bucket, &encode_dir_object(&entry.name), options).await.map(|_| ())
    }
}

#[cfg(test)]
#[path = "expire_run_tests.rs"]
mod expire_run_tests;
