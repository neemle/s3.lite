use s3lite_ctx::Ctx;
use s3lite_urlkit as url;
use anyhow::{Result, anyhow};
use crate::batch_authz::is_batch_job_authz_error;
use crate::batch_expire::is_err_object_locked;
use crate::batch_handlers::part_01_global_batch_config::BatchJobRequest;
use crate::batch_handlers::part_05_batch_job_info::{BATCH_REPL_JOB_DEFAULT_RETRIES, BATCH_REPL_JOB_DEFAULT_RETRY_DELAY};
use crate::batch_handlers::part_10_batch_job_pool::BATCH_JOB_METRIC_REPLICATION;
use crate::batch_handlers::part_11_batch_job_trace::lookup_style;
use crate::batch_job_info::{BatchJobInfo, BatchJobInfoRef};
use crate::batch_ports::BatchSlots;
use crate::batch_replicate::{
    BATCH_JOB_REPLICATE_RESOURCE_S3, BatchJobReplicateCredentials, BatchJobReplicateSource,
    BatchJobReplicateTarget, BatchJobReplicateV1,
};
use crate::batch_retry::{
    BatchActor, BatchRun, batch_listing_error, batch_unavailable, is_batch_job_stopped,
    is_batch_job_unavailable,
};
use s3lite_admin_types::logger::log;
use s3lite_bucket_rules::domain::bucket_rules::replication;
use s3lite_config::internal::config::api;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::hubs::iam::notify;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{
    AppState, BucketEncryptionQueries, BucketMetadataStore, BucketObjectLockQueries,
    BucketPolicyQueries, BucketQuotaQueries, BucketVersioningQueries,
};
use s3lite_service_core::cmd::hub_ports::{LifecycleSysHandle, ReplicationStatsReports, TierConfigEditing};
use s3lite_service_core::cmd::logging::{batch_log_if, batch_log_once_if};
use s3lite_types::cmd::{ObjectInfo, is_err_object_not_found, is_err_version_not_found};
use s3lite_types::prelude::Error;
use s3lite_xl_storage::host::XlStorageHost;
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::s3_client as s3c;
use crate::s3_client::pkg::credentials;
use crate::pkg::env;
use crate::pkg::workers;
use super::part_03_impl_batch_job_replicate_v1::SourceListing;
use super::part_07_impl_batch_job_replicate_v1::SourceWalk;
use super::replication_filter::ObjectFilter;

const WORKERS_ENV: &str = "_S3LITE_BATCH_REPLICATION_WORKERS";

/// Stops a run on an error: a denial of the submitter refuses the job, any error ends the attempt.
type StopFn = Arc<dyn Fn(Error) + Send + Sync>;

/// The remote end of a replication job: where its client connects and how it signs in.
#[derive(Clone, Copy)]
pub struct RemoteEndpoint<'a> {
    endpoint: &'a str,
    credentials: &'a BatchJobReplicateCredentials,
    path_style: &'a str,
}

impl<'a> RemoteEndpoint<'a> {
    pub fn of_source(source: &'a BatchJobReplicateSource) -> Self {
        RemoteEndpoint { endpoint: &source.endpoint, credentials: &source.creds, path_style: &source.path }
    }

    pub fn of_target(target: &'a BatchJobReplicateTarget) -> Self {
        RemoteEndpoint { endpoint: &target.endpoint, credentials: &target.creds, path_style: &target.path }
    }
}

impl BatchJobReplicateV1 {
    /// A client for the remote end of the job; its requests name the job in the application info.
    pub fn connect(&self, remote: RemoteEndpoint<'_>, replication: &ReplState, job_id: &str) -> Result<s3c::Core> {
        let parsed = url::parse_text(remote.endpoint)?;
        let credentials = remote.credentials;
        let core = s3c::new_core(
            &parsed.host,
            &s3c::Options {
                creds: credentials::new_static_v4(&credentials.access_key, &credentials.secret_key, &credentials.session_token),
                secure: parsed.scheme == "https",
                transport: replication.instance_transport(),
                bucket_lookup: lookup_style(remote.path_style),
                max_retries: s3c::NO_RETRIES,
                ..Default::default()
            },
        )?;
        core.set_app_info(&format!("s3lite-{BATCH_JOB_PREFIX}"), &format!("{} {}", self.api_version, job_id));
        Ok(core)
    }

    /// Whether the source or the target of the job is an S3 service rather than an s3.lite cluster.
    pub fn involves_s3(&self) -> bool {
        self.target.type_ == BATCH_JOB_REPLICATE_RESOURCE_S3 || self.source.type_ == BATCH_JOB_REPLICATE_RESOURCE_S3
    }

    /// The prefixes of the source to copy; the whole bucket when the job names none.
    pub fn listing_prefixes(&self) -> Vec<String> {
        let prefixes = self.source.prefix.prefixes();
        if prefixes.is_empty() { vec![String::new()] } else { prefixes }
    }
}

/// What the copy of one object works with.
#[derive(Clone, Copy)]
pub struct ReplicationEnv<'a> {
    pub ctx: &'a Ctx,
    pub api: &'a dyn ObjectLayer,
    pub core: &'a s3c::Core,
    pub actor: BatchActor<'a>,
}

/// Which way a replication job copies.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    /// From the remote source into a bucket of this cluster.
    Pull,
    /// From a bucket of this cluster to the remote target.
    Push,
}

/// What a failed copy of one object means for the job.
enum Verdict {
    /// The job is refused or its dependencies are down: the attempt ends.
    Stop,
    /// The object is not counted: it is already copied, gone, or the attempt is over.
    Ignore,
    /// A locked destination version is left as it is: the job completes with it skipped.
    Skip,
    Fail,
}

impl Direction {
    /// The bucket the progress of the job records as the last one replicated.
    fn tracked_bucket(self, replication: &BatchJobReplicateV1) -> &str {
        match self {
            Direction::Pull => &replication.target.bucket,
            Direction::Push => &replication.source.bucket,
        }
    }

    fn judge(self, ctx: &Ctx, error: &Error) -> Verdict {
        if is_batch_job_stopped(error) {
            return Verdict::Stop;
        }
        if ctx.err().is_some() {
            return Verdict::Ignore;
        }
        match self {
            Direction::Pull if is_err_object_locked(error) => return Verdict::Skip,
            // A failed precondition means the object is copied over already.
            Direction::Push if s3c::to_error_response(error).code == "PreconditionFailed" => return Verdict::Ignore,
            _ => {}
        }
        // The object must be deleted concurrently: allow these failures but do not count them.
        if is_err_version_not_found(error) || is_err_object_not_found(error) {
            return Verdict::Ignore;
        }
        Verdict::Fail
    }
}

/// How an attempt of a run ended.
enum AttemptEnd {
    Finished(Result<()>),
    Failed,
    Succeeded,
}

/// The progress record of a run. It is shared by the workers of the run, so it lives on the heap until the run is dropped.
struct OwnedProgress(BatchJobInfoRef);

impl OwnedProgress {
    fn new(job: &BatchJobRequest) -> Self {
        let info = BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), start_time: job.started, ..Default::default() };
        OwnedProgress(BatchJobInfoRef(Box::into_raw(Box::new(info))))
    }

    /// Loads the saved progress of the job and checks its submitter. Returns whether the job has to run.
    async fn prepare(&self, ctx: &Ctx, api: &dyn ObjectLayer, job: &BatchJobRequest, app: &'static AppState) -> Result<bool> {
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

/// One run of a replication job: the attempts that copy its objects, with the progress they report.
pub(crate) struct ReplicationRun {
    pub replication: Arc<BatchJobReplicateV1>,
    pub job: Arc<BatchJobRequest>,
    pub api: Arc<dyn ObjectLayer>,
    pub core: Arc<s3c::Core>,
    pub filter: Arc<ObjectFilter>,
    pub direction: Direction,
    app: &'static AppState,
    progress: OwnedProgress,
    retry_attempts: i64,
    retry_delay: i64,
}

impl ReplicationRun {
    /// Prepares the run of a job, resuming its saved progress. `None` when the job has nothing left to run.
    pub async fn begin(replication: &BatchJobReplicateV1, ctx: &Ctx, api: Arc<dyn ObjectLayer>, job: Arc<BatchJobRequest>, app: &'static AppState) -> Result<Option<Self>> {
        let progress = OwnedProgress::new(&job);
        if !progress.prepare(ctx, &*api, &job, app).await? {
            return Ok(None);
        }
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
        let info = self.progress.0.get();
        let _guard = info.mu.write();
        info.versions_skipped_locked = 0;
    }

    fn stop_handler(&self, ctx: &Ctx) -> StopFn {
        let (ctx, progress) = (ctx.clone(), self.progress.0);
        Arc::new(move |error: Error| {
            if is_batch_job_authz_error(&error) {
                progress.get().refuse(&error);
            }
            ctx.cancel_with_cause(Some(error));
        })
    }

    /// Copies one object on a worker and records the outcome in the progress of the job.
    async fn replicate_object(&self, ctx: &Ctx, object: &ObjectInfo, attempt: i64, stop: &StopFn) {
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
                self.progress.0.get().count_skipped();
                self.app.batch.job_metrics().save(&self.job.id, self.progress.0.get());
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
        self.progress.0.get().track_current_bucket_object(bucket, object, success);
        // persist in-memory state to disk after every 10secs.
        self.persist(ctx, Duration::from_secs(10), "updateAfter2").await;
        let wait = self.app.batch.batch_config.read().replication_wait();
        if wait > Duration::ZERO {
            tokio::time::sleep(wait).await;
        }
    }

    /// Publishes the progress to the metrics and saves it to disk unless it was saved less than `throttle` ago.
    async fn persist(&self, ctx: &Ctx, throttle: Duration, site: &str) {
        self.app.batch.job_metrics().save(&self.job.id, self.progress.0.get());
        let saved = self.progress.0.get().update_after(ctx, &*self.api, throttle, &self.job).await;
        self.log(ctx, saved.err().as_ref(), site);
    }

    async fn notify(&self, ctx: &Ctx) {
        if let Err(error) = self.replication.notify(&self.app.repl, ctx, self.progress.0.get()).await {
            self.log(ctx, Some(&anyhow!("unable to notify {error}")), "notify");
        }
    }

    /// Settles the attempt after its workers are done: a refused, canceled or failed attempt ends the run or is retried.
    async fn finish_attempt(&self, ctx: &Ctx, attempt: i64) -> AttemptEnd {
        let info = self.progress.0.get();
        if info.refused() {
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
            info.reset_replication_attempt();
            let run = BatchRun { ctx, api: &*self.api, job: &self.job };
            return AttemptEnd::Finished(info.save_paused(self.app, run, cause).await);
        }
        info.retry_attempts = attempt;
        info.complete = info.objects_failed == 0 && info.delete_markers_failed == 0;
        info.failed = !info.complete;
        self.persist(ctx, Duration::ZERO, "updateAfter3").await;
        self.notify(ctx).await;
        ctx.cancel_with_cause(None);
        if !info.failed {
            return AttemptEnd::Succeeded;
        }
        info.reset_replication_attempt();
        AttemptEnd::Failed
    }

    async fn pause_before_retry(&self) {
        let delay = self.retry_delay as f64;
        let jitter = rand::random::<f64>();
        tokio::time::sleep(Duration::from_nanos((delay + jitter * delay) as u64)).await;
    }
}

/// Hands the objects found by a scan of the source to the workers of one attempt.
pub(crate) struct Dispatch {
    run: Arc<ReplicationRun>,
    ctx: Ctx,
    stop: StopFn,
    attempt: i64,
    workers: Arc<workers::Workers>,
    current_name: String,
    skipping_versions: bool,
}

impl Dispatch {
    fn new(run: &Arc<ReplicationRun>, ctx: &Ctx, attempt: i64) -> Result<Self> {
        let default_workers = (std::thread::available_parallelism().map_or(1, std::num::NonZero::get) / 2).to_string();
        let worker_count: i64 = env::get_value(WORKERS_ENV, &default_workers).parse::<i64>()?;
        Ok(Dispatch {
            run: run.clone(),
            ctx: ctx.clone(),
            stop: run.stop_handler(ctx),
            attempt,
            workers: Arc::new(workers::new(worker_count)?),
            current_name: String::new(),
            skipping_versions: false,
        })
    }

    /// Ends the attempt after the scan of the source failed.
    pub(crate) fn fail_listing(&self, error: Error) {
        self.ctx.cancel_with_cause(batch_listing_error(error));
    }

    /// Ends the attempt on `error`; a denial of the submitter refuses the job.
    pub fn stop(&self, error: Error) {
        (self.stop)(error);
    }

    /// Copies the object on a worker, as soon as one is free.
    pub(crate) async fn submit(&mut self, is_delete_marker: bool, object: ObjectInfo) {
        if object.name != self.current_name {
            self.current_name = object.name.clone();
            // One of source/target is s3: skip a delete marker and all versions under the same object name.
            self.skipping_versions = is_delete_marker && self.run.replication.involves_s3();
        }
        if self.skipping_versions {
            return;
        }
        self.workers.take().await;
        let (run, ctx, stop, workers, attempt) = (self.run.clone(), self.ctx.clone(), self.stop.clone(), self.workers.clone(), self.attempt);
        tokio::spawn(async move {
            run.replicate_object(&ctx, &object, attempt, &stop).await;
            workers.give();
        });
    }

    async fn wait_for_workers(&self) {
        self.workers.wait().await;
    }
}
