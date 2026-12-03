use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::internal::bucket::replication;
use s3lite_types::reloc::usage_cache::ReplicationConfig;
use crate::bucket_replication::constants::{RESYNC_PARALLEL_ROUTINES, RESYNC_WORKER_INBOX};
use crate::bucket_replication::target_resync::final_resync_status;
use crate::bucket_replication::resync_replication::object_needs_resync_for_arn;
use crate::bucket_replication::err_resync_canceled::ErrResyncCanceled;
use crate::bucket_replication::resync_progress::ResyncProgress;
use crate::bucket_replication::resync_worker::ResyncWorker;

/// The run of the resync of one target of a bucket.
pub(super) struct ResyncRun {
    pub(super) resyncer: Arc<ReplicationResyncer>,
    pub(super) ctx: Ctx,
    pub(super) object_api: Arc<dyn ObjectLayer>,
    pub(super) heal: bool,
    pub(super) options: ResyncOpts,
}

impl ResyncRun {
    pub(super) fn app(&self) -> &'static AppState {
        self.resyncer.app
    }

    pub(super) async fn execute(&self, cancel: &Ctx) {
        // TODO(port): Go `defer` blocks are emulated by running the body in an async block and running the deferred code after it (LIFO).
        // block till a worker is available
        if !self.acquire_worker().await {
            return;
        }
        let mut progress = ResyncProgress { status: RESYNC_FAILED, workers: Vec::new(), handles: Vec::new(), results: None };
        self.walk_and_dispatch(&mut progress).await;
        self.finish(progress, cancel).await;
    }

    async fn acquire_worker(&self) -> bool {
        let worker_rx = self.resyncer.worker_ch_rx.clone();
        tokio::select! {
            _ = async { worker_rx.lock().await.recv().await } => true,
            _ = self.ctx.cancelled() => {
                self.mark_canceled().await;
                false
            }
        }
    }

    async fn mark_canceled(&self) {
        if self.ctx.cause().is_some_and(|error| error.is::<ErrResyncCanceled>()) {
            let status = self.resyncer.mark_status(RESYNC_CANCELED, &self.options, self.object_api.clone()).await;
            let repl = &self.app().repl;
            repl.site_resync_metrics.inc_bucket(repl, &self.options, status);
        }
    }

    /// The config of the bucket and the client of the target, when the target can be resynced.
    async fn prepare(&self) -> Option<(ReplicationConfig, Arc<TargetClient>)> {
        let (ctx, options) = (&self.ctx, &self.options);
        let repl = &self.app().repl;
        let config = get_replication_config(&self.app().buckets, ctx, &options.bucket).await
            .inspect_err(|error| repl_log_if(ctx, anyhow!("replication resync of {} for arn {} failed with {}", options.bucket, options.arn, error), &[])).ok()?;
        let targets = repl.targets().list_bucket_targets(ctx, &options.bucket)
            .inspect_err(|error| repl_log_if(ctx, anyhow!("replication resync of {} for arn {} failed  {}", options.bucket, options.arn, error), &[])).ok()?;
        let target_arns = config.as_ref()?.filter_target_arns(&replication::ObjectOpts {
            op_type: replication::RESYNC_REPLICATION_TYPE,
            target_arn: options.arn.clone(),
            ..Default::default()
        });
        if target_arns.len() != 1 {
            repl_log_if(ctx, anyhow!("replication resync failed for {} - arn specified {} is missing in the replication config", options.bucket, options.arn), &[]);
            return None;
        }
        let Some(client) = repl.targets().get_remote_target_client(&options.bucket, &options.arn) else {
            repl_log_if(ctx, anyhow!("replication resync failed for {} - target could not be created for arn {}", options.bucket, options.arn), &[]);
            return None;
        };
        Some((ReplicationConfig { config, remotes: Some(targets) }, client))
    }

    /// The object that the previous run of a failed or unfinished resync stopped at.
    async fn last_checkpoint(&self) -> String {
        let state = {
            let _g = self.resyncer.rw_mutex.read().await;
            let bucket_status = self.resyncer.status_map.lock().get(&self.options.bucket).cloned().unwrap_or_default();
            bucket_status.targets_map.get(&self.options.arn).cloned().unwrap_or_default()
        };
        if state.resync_status == RESYNC_STARTED || state.resync_status == RESYNC_FAILED {
            return state.object;
        }
        String::new()
    }

    /// Starts the workers and walks the bucket, handing the objects to them.
    async fn walk_and_dispatch(&self, progress: &mut ResyncProgress) {
        // Allocate new results channel to receive ObjectInfo.
        let (walked_tx, walked) = tokio::sync::mpsc::channel::<ItemOrErr<ObjectInfo>>(1);
        let Some((config, client)) = self.prepare().await else {
            return;
        };
        // mark resync status as resync started
        if !self.heal && self.resyncer.mark_status(RESYNC_STARTED, &self.options, self.object_api.clone()).await != RESYNC_STARTED {
            return;
        }

        // Walk through all object versions - Walk() is always in ascending order needed to ensure
        // delete marker replicated to target after object version is first created.
        if let Err(err) = self.object_api.walk(&self.ctx, BucketPrefix::new(&self.options.bucket, ""), walked_tx, WalkOptions::default()).await {
            repl_log_if(&self.ctx, err, &[]);
            return;
        }

        let last_checkpoint = self.last_checkpoint().await;
        // results consumes each worker's per-object outcome and folds it into the
        // in-memory status. finish() (deferred below) stops the workers and drains
        // every result before the deferred markStatus persists, so a Completed status
        // cannot race the last incStats. Registered after the markStatus finalizer, so
        // LIFO runs finish first.
        let results = self.resyncer.new_resync_results(&self.options);
        let results_ch = results.ch.clone().unwrap();
        progress.results = Some(results);
        self.spawn_workers(progress, &client, &results_ch);
        drop(results_ch);
        if self.dispatch(walked, &progress.workers, last_checkpoint, &config).await {
            progress.status = RESYNC_COMPLETED;
        }
    }

    fn spawn_workers(&self, progress: &mut ResyncProgress, client: &Arc<TargetClient>, results_ch: &tokio::sync::mpsc::Sender<TargetReplicationResyncStatus>) {
        for _ in 0..RESYNC_PARALLEL_ROUTINES {
            let (worker_tx, worker_rx) = tokio::sync::mpsc::channel::<ReplicateObjectInfo>(RESYNC_WORKER_INBOX);
            progress.workers.push(Some(worker_tx));
            let worker = ResyncWorker {
                resyncer: self.resyncer.clone(),
                ctx: self.ctx.clone(),
                client: client.clone(),
                options: self.options.clone(),
                object_api: self.object_api.clone(),
                results_ch: results_ch.clone(),
            };
            progress.handles.push(tokio::spawn(worker.run(worker_rx)));
        }
    }

    /// Hands the walked objects to the workers. Returns whether the walk completed.
    async fn dispatch(&self, mut walked: tokio::sync::mpsc::Receiver<ItemOrErr<ObjectInfo>>, workers: &[Option<tokio::sync::mpsc::Sender<ReplicateObjectInfo>>], mut last_checkpoint: String, config: &ReplicationConfig) -> bool {
        loop {
            let item = tokio::select! {
                _ = self.ctx.cancelled() => return false,
                item = walked.recv() => item,
            };
            let Some(item) = item else {
                return true; // the walk is complete
            };
            if let Some(err) = item.err {
                repl_log_if(&self.ctx, err, &[]);
                return false;
            }
            if self.heal && !last_checkpoint.is_empty() && last_checkpoint != item.item.name {
                continue;
            }
            last_checkpoint = String::new();
            let info = get_heal_replicate_object_info(self.app(), item.item, config).await;
            // Scope dispatch to this resync's target: the worker pool is for
            // opts.arn, so skip objects that only need resync for a different
            // target (each target has its own resync). Without this, a cross-target
            // object leaves opts.arn absent from its per-object result and is
            // miscounted as an opts.arn failure.
            if object_needs_resync_for_arn(&info, &self.options.arn) && !self.send_to_worker(workers, info).await {
                return false;
            }
        }
    }

    async fn send_to_worker(&self, workers: &[Option<tokio::sync::mpsc::Sender<ReplicateObjectInfo>>], info: ReplicateObjectInfo) -> bool {
        let hash = xxhash_rust::xxh3::xxh3_64(format!("{}{}", info.bucket, info.name).as_bytes());
        let worker = workers[(hash % RESYNC_PARALLEL_ROUTINES as u64) as usize].clone().unwrap();
        tokio::select! {
            _ = self.ctx.cancelled() => false,
            _ = worker.send(info) => true,
        }
    }

    /// Drains the workers and results, then persists the final status.
    pub(super) async fn finish(&self, mut progress: ResyncProgress, cancel: &Ctx) {
        // deferred #3 (registered last, runs first)
        if let Some(mut results) = progress.results {
            if progress.status != RESYNC_COMPLETED {
                cancel.cancel();
            }
            // Exactly one finish: success drains with a live context; errors stop
            // blocked workers first. Both drain counts before persisting status.
            results.finish(&mut progress.workers, &mut progress.handles).await;
        }
        // deferred #2
        // Runs after workers/results drain and before our own deferred cancel.
        let status = final_resync_status(progress.status, self.ctx.cause().as_deref());
        let status = self.resyncer.mark_status(status, &self.options, self.object_api.clone()).await;
        let repl = &self.app().repl;
        repl.site_resync_metrics.inc_bucket(repl, &self.options, status);
        let _ = self.resyncer.worker_ch.send(()).await;
    }
}
