use crate::prelude::{Error, Result};
use crate::{
    AppState, BatchError, BatchJobInfo, BucketPrefix, HostPorts, ItemOrErr,
    ObjectInfo, ObjectLayer, SLASH_PATH_SEPARATOR, WalkOptions,
    batch_job_retry_delay, batch_log_if, delete_config, get_proxy_endpoint_local_index,
    parse_request_token,
};
use std::sync::Arc;
use std::time::Duration;
use std::collections::HashSet;
use s3lite_ctx::Ctx;
use crate::batch_handlers::constants::{BATCH_JOB_PREFIX, BATCH_JOB_REPORTS_PREFIX, OLD_JOBS_EXPIRATION};
use crate::batch_handlers::batch_object::batch_time_since;
use crate::batch_handlers::batch_job_request::BatchJobRequest;
use crate::batch_handlers::batch_job_pool_state::BatchJobPoolState;
use crate::batch_handlers::manifest_results::ManifestResults;

// BatchJobPool batch job pool
pub struct BatchJobPool {
    pub ctx: Ctx,
    pub obj_layer: Arc<dyn ObjectLayer>,
    pub mu: parking_lot::Mutex<()>,
    pub job_ch: tokio::sync::mpsc::Sender<Arc<BatchJobRequest>>,
    pub job_ch_rx: Arc<tokio::sync::Mutex<tokio::sync::mpsc::Receiver<Arc<BatchJobRequest>>>>,
    pub jmu: parking_lot::Mutex<BatchJobPoolState>, // protects jobOwners and discoveryDone
    pub worker_kill_ch: tokio::sync::mpsc::Sender<()>,
    pub worker_kill_rx: Arc<tokio::sync::Mutex<tokio::sync::mpsc::Receiver<()>>>,
    pub worker_size: std::sync::atomic::AtomicI64,
    // The state the jobs of this pool report to and read (batch metrics and config, bucket systems, IAM).
    pub app: &'static AppState,
    pub host: HostPorts<'static>,
}

impl BatchJobPool {
pub async fn cleanup_reports(&self, random_wait: &(dyn Fn() -> Duration + Send + Sync)) {
        let mut wait = random_wait();

        loop {
            tokio::select! {
                _ = self.ctx.cancelled() => {
                    return;
                }
                _ = tokio::time::sleep(wait) => {
                    self.cleanup_reports_once().await;
                    wait = random_wait();
                }
            }
        }
    }

async fn cleanup_reports_once(&self) {
        let (results_tx, mut results) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(100);
        let ctx = self.ctx.child();
        let reports = BucketPrefix::new(self.obj_layer.sys_dirs().meta(), BATCH_JOB_REPORTS_PREFIX);
        if let Err(error) = self.obj_layer.walk(&ctx, reports, results_tx, WalkOptions::default()).await {
            batch_log_if(&self.ctx, Some(&error), &[]);
            ctx.cancel();
            return;
        }
        while let Some(result) = results.recv().await {
            if let Some(error) = &result.err {
                batch_log_if(&self.ctx, Some(error), &[]);
                continue;
            }
            self.remove_report_if_old(&ctx, &result.item.name).await;
        }
        ctx.cancel();
    }

// Removes the report of a job that finished long ago, and the job.
    async fn remove_report_if_old(&self, ctx: &Ctx, report_path: &str) {
        let mut info = BatchJobInfo::default();
        if let Err(error) = info.load_by_path(ctx, &*self.obj_layer, report_path).await {
            batch_log_if(ctx, Some(&error), &[]);
            return;
        }
        if !(info.complete || info.failed) || batch_time_since(info.last_update) <= OLD_JOBS_EXPIRATION {
            return;
        }
        // Remove the job before its report, so that a finished
        // job is never resumed without its outcome.
        if !info.job_id.is_empty()
            && let Err(error) = (BatchJobRequest { id: info.job_id.clone(), ..Default::default() }).delete(ctx, &*self.obj_layer).await
        {
            batch_log_if(ctx, Some(&error), &[]);
            return;
        }
        let _ = delete_config(ctx, &self.obj_layer, report_path).await;
    }

pub async fn resume(&self, random_wait: &(dyn Fn() -> Duration + Send + Sync)) {
        self.resume_with(random_wait, &batch_job_retry_delay).await;
    }

/// The discovery of the stored jobs: the first scan after `random_wait`, each retry after what `retry_delay` says for the retry.
    pub async fn resume_with(&self, random_wait: &(dyn Fn() -> Duration + Send + Sync), retry_delay: &(dyn Fn(u32) -> Duration + Send + Sync)) {
        // defer j.finishDiscovery()
        let mut wait = random_wait();
        // A retry scans the manifest prefix again, but only unadmitted paths may
        // create owners. A worker can finish (and release ownership) before a
        // later scan; re-admitting that manifest could rerun a failed partial job.
        let mut admitted: HashSet<String> = HashSet::new();
        let mut retries: u32 = 0;
        loop {
            tokio::select! {
                _ = self.ctx.cancelled() => {
                    self.finish_discovery();
                    return;
                }
                _ = tokio::time::sleep(wait) => {}
            }
            if !self.resume_once(&mut admitted).await {
                self.finish_discovery();
                return;
            }
            wait = retry_delay(retries);
            retries += 1;
        }
    }

// resumeOnce returns whether discovery was incomplete. Already removed or
    // canceled manifests are settled; uncertain reads remain eligible for retry.
    pub async fn resume_once(&self, admitted: &mut HashSet<String>) -> bool {
        let (results_tx, mut results) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(100);
        let ctx = self.ctx.child();
        let manifests = BucketPrefix::new(self.obj_layer.sys_dirs().meta(), BATCH_JOB_PREFIX);
        if let Err(error) = self.obj_layer.walk(&ctx, manifests, results_tx, WalkOptions::default()).await {
            batch_log_if(&self.ctx, Some(&error), &[]);
            ctx.cancel();
            return true;
        }
        let incomplete = self.admit_manifests(&ctx, &mut results, admitted).await;
        ctx.cancel();
        incomplete
    }

// Queues the jobs of the manifests found. Returns whether discovery was incomplete; a canceled one is not.
    async fn admit_manifests(&self, ctx: &Ctx, results: &mut ManifestResults, admitted: &mut HashSet<String>) -> bool {
        let mut incomplete = false;
        loop {
            let result = tokio::select! {
                _ = ctx.cancelled() => return false,
                next = results.recv() => match next {
                    Some(result) => result,
                    None => return incomplete,
                },
            };
            incomplete |= self.admit_manifest(ctx, result, admitted).await;
        }
    }

// Queues the job of one manifest. Returns whether the manifest left discovery incomplete.
    async fn admit_manifest(&self, ctx: &Ctx, result: ItemOrErr<ObjectInfo>, admitted: &mut HashSet<String>) -> bool {
        if let Some(error) = &result.err {
            batch_log_if(&self.ctx, Some(error), &[]);
            return true;
        }
        let name = &result.item.name;
        // ignore batch-replicate.bin and batch-rotate.bin entries
        if name.starts_with(&format!("{BATCH_JOB_REPORTS_PREFIX}{SLASH_PATH_SEPARATOR}")) || admitted.contains(name) {
            return false;
        }
        let mut request = BatchJobRequest::default();
        if let Err(error) = request.load(ctx, &*self.obj_layer, name).await {
            return Self::log_unreadable_manifest(ctx, &error);
        }
        let (_, node_index) = parse_request_token(&request.id);
        if node_index > -1 && get_proxy_endpoint_local_index(&self.host.node.proxy_endpoints()) != node_index as i64 {
            // This job doesn't belong on this node.
            return false;
        }
        // A tombstone is authoritative even if Walk saw the manifest before cancellation removed it from storage; a pool that
        // has stopped has nothing left to discover (the manifest has an ID, so these are the only refusals).
        if self.queue_job(request).is_ok() {
            admitted.insert(name.clone());
        }
        false
    }

// Logs a manifest that cannot be loaded. Returns whether another storage read may recover it.
    fn log_unreadable_manifest(ctx: &Ctx, error: &Error) -> bool {
        if s3lite_errkit::has(error, &BatchError::NoSuchJob) {
            return false;
        }
        batch_log_if(ctx, Some(error), &[]);
        // Unsupported or malformed definitions cannot recover through
        // another storage read. Keep them on disk for inspection, but
        // do not let one prevent discovery and report cleanup finishing.
        !s3lite_errkit::has(error, &BatchError::InvalidBatchJobManifest)
    }

// AddWorker adds a replication worker to the pool
    pub async fn add_worker(&self) {
        loop {
            tokio::select! {
                _ = self.ctx.cancelled() => {
                    return;
                }
                job = async { self.job_ch_rx.lock().await.recv().await } => {
                    let Some(job) = job else { return };
                    self.run_job(&job).await;
                }
                _ = async { self.worker_kill_rx.lock().await.recv().await } => {
                    return;
                }
            }
        }
    }

async fn run_job(&self, job: &Arc<BatchJobRequest>) {
        if !self.begin_job(job) {
            return;
        }
        let failure = self.start_job(job).await.err();
        if let Some(error) = &failure {
            batch_log_if(&self.ctx, Some(error), &[]);
        }
        self.finish_job(job, failure.as_ref());
    }

async fn start_job(&self, job: &Arc<BatchJobRequest>) -> Result<()> {
        let object_layer = self.obj_layer.clone();
        if let Some(replicate) = job.replicate.as_ref() {
            replicate.start(&job.ctx, object_layer, job.clone(), self.app).await
        } else if let Some(key_rotate) = job.key_rotate.as_ref() {
            key_rotate.start(&job.ctx, object_layer, (**job).clone(), self.app).await
        } else if let Some(expire) = job.expire.as_ref() {
            expire.start(&job.ctx, object_layer, job, self.app).await
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
#[path = "batch_job_pool_tests.rs"]
mod batch_job_pool_tests;
