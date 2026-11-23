use crate::*;
use crate::prelude::*;
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use crate::internal::bucket::replication;
use crate::bucket_replication::constants::RESYNC_TIME_INTERVAL;
use crate::bucket_replication::target_resync::start_resync_results;
use crate::bucket_replication::resync_replication::{load_bucket_resync_metadata, pending_resync_status, save_resync_status};
use crate::bucket_replication::err_resync_canceled::ErrResyncCanceled;
use crate::bucket_replication::resync_results::ResyncResults;
use crate::bucket_replication::resync_run::ResyncRun;
use crate::bucket_replication::resync_trace::ResyncTrace;

impl ReplicationResyncer {
    /// PersistToDisk persists in-memory resync metadata stats to disk at periodic intervals
    pub async fn persist_to_disk(&self, ctx: &Ctx, object_api: Arc<dyn ObjectLayer>) {
        let resync_timer = tokio::time::sleep(RESYNC_TIME_INTERVAL);
        tokio::pin!(resync_timer);

        // For each bucket name, store the last timestamp of the
        // successful save of replication status in the backend disks.
        let mut last_resync_status_save: HashMap<String, Timestamp> = HashMap::new();

        loop {
            tokio::select! {
                _ = &mut resync_timer => {
                    self.save_changed_status(ctx, &object_api, &mut last_resync_status_save).await;
                    resync_timer.set(tokio::time::sleep(RESYNC_TIME_INTERVAL));
                }
                _ = ctx.cancelled() => {
                    // server could be restarting - need
                    // to exit immediately
                    return;
                }
            }
        }
    }

    /// Saves the resync status of the buckets that have a resync not finished, or a stats update not saved yet.
    async fn save_changed_status(&self, ctx: &Ctx, object_api: &Arc<dyn ObjectLayer>, last_save: &mut HashMap<String, Timestamp>) {
        let _guard = self.rw_mutex.read().await;
        let snapshot: Vec<(String, BucketReplicationResyncStatus)> = self.status_map.lock().iter().map(|(bucket, status)| (bucket.clone(), status.clone())).collect();
        for (bucket, status) in &snapshot {
            // Save the replication status if one resync to any bucket target is still not finished
            let unfinished = status.targets_map.values().any(|target| target.last_update == *TIME_SENTINEL);
            // Save the replication status if a new stats update is found and not saved in the backend yet
            let updated = status.last_update > last_save.get(bucket).cloned().unwrap_or_default();
            if !unfinished && !updated {
                continue;
            }
            match save_resync_status(ctx, bucket, status, object_api.clone()).await {
                Err(error) => repl_log_if(ctx, anyhow!("could not save resync metadata to drive for {bucket} - {error}"), &[]),
                Ok(_) => {
                    last_save.insert(bucket.clone(), status.last_update);
                }
            }
        }
    }
}

impl ReplicationResyncer {
    /// Registration and cancellation share the status lock. A queued run therefore
    /// cannot miss cancellation between publishing its status and taking a slot.
    pub async fn register_resync(&self, parent: &Ctx, options: &ResyncOpts) -> Option<(Ctx, Ctx)> {
        let _g = self.rw_mutex.write().await;
        let state = match self.status_map.lock().get(&options.bucket).and_then(|bucket_status| bucket_status.targets_map.get(&options.arn)).cloned() {
            Some(state) if state.resync_id == options.resync_id => state,
            _ => return None,
        };
        if self.cancel_resyncs.lock().contains_key(options) {
            return None;
        }
        let ctx = parent.child();
        let cancel = ctx.clone();
        // (Go: nil map check; HashMap is always initialised)
        // the cancel handle is shared between the map and the caller
        self.cancel_resyncs.lock().insert(options.clone(), cancel.clone());
        if state.resync_status == RESYNC_CANCELED {
            cancel.cancel_with_cause(Some(anyhow::Error::new(ErrResyncCanceled)));
        }
        Some((ctx, cancel))
    }

    pub async fn cancel_resync_id(&self, resync_id: &str) {
        let _g = self.rw_mutex.write().await;
        for bucket_status in self.status_map.lock().values_mut() {
            Self::cancel_states(bucket_status, resync_id);
        }
        for (_, cancel) in self.cancel_resyncs.lock().iter().filter(|(options, _)| options.resync_id == resync_id) {
            cancel.cancel_with_cause(Some(anyhow::Error::new(ErrResyncCanceled)));
        }
    }

    /// Marks the resyncs of `resync_id` that are not running yet or still running as canceled.
    fn cancel_states(bucket_status: &mut BucketReplicationResyncStatus, resync_id: &str) {
        for state in bucket_status.targets_map.values_mut() {
            if state.resync_id == resync_id && (state.resync_status == RESYNC_PENDING || state.resync_status == RESYNC_STARTED) {
                state.resync_status = RESYNC_CANCELED;
                state.last_update = utc_now();
                bucket_status.last_update = state.last_update;
            }
        }
    }

    /// mark status of replication resync on remote target for the bucket
    pub async fn mark_status(&self, status: ResyncStatusType, options: &ResyncOpts, obj_api: Arc<dyn ObjectLayer>) -> ResyncStatusType {
        let mut status = status;
        let _g = self.rw_mutex.write().await;

        let mut bucket_status = self.status_map.lock().get(&options.bucket).cloned().unwrap_or_default();
        let mut state = match bucket_status.targets_map.get(&options.arn) {
            Some(state) if state.resync_id == options.resync_id => state.clone(),
            _ => return NO_RESYNC,
        };
        // A cancel may win the lock after the finalizer checked its context.
        // Persist that cancellation, never a stale Started/Completed result.
        if state.resync_status == RESYNC_CANCELED {
            status = RESYNC_CANCELED;
        }
        state.last_update = utc_now();
        state.resync_status = status;
        bucket_status.targets_map.insert(options.arn.clone(), state);
        bucket_status.last_update = utc_now();
        self.status_map.lock().insert(options.bucket.clone(), bucket_status.clone());

        let ctx = Ctx::background().with_timeout(Duration::from_secs(1));
        let _ = save_resync_status(&ctx, &options.bucket, &bucket_status, obj_api).await;
        ctx.cancel();
        status
    }

    /// update replication resync stats for bucket's remote target
    pub async fn inc_stats(&self, ts: &TargetReplicationResyncStatus, options: &ResyncOpts) -> bool {
        let _g = self.rw_mutex.write().await;
        let mut bucket_status = self.status_map.lock().get(&options.bucket).cloned().unwrap_or_default();
        let mut state = match bucket_status.targets_map.get(&options.arn) {
            Some(state) if state.resync_id == options.resync_id && state.resync_status != RESYNC_CANCELED => state.clone(),
            _ => return false,
        };
        state.object = ts.object.clone();
        state.replicated_count += ts.replicated_count;
        state.failed_count += ts.failed_count;
        state.replicated_size += ts.replicated_size;
        state.failed_size += ts.failed_size;
        bucket_status.targets_map.insert(options.arn.clone(), state);
        bucket_status.last_update = utc_now();
        self.status_map.lock().insert(options.bucket.clone(), bucket_status);
        true
    }
}

impl ReplicationResyncer {
    /// newResyncResults starts the result-consuming goroutine that folds each worker
    /// result into the bucket's resync status.
    pub fn new_resync_results(self: &Arc<Self>, options: &ResyncOpts) -> ResyncResults {
        let resyncer = self.clone();
        let options = options.clone();
        start_resync_results(Arc::new(move |status: TargetReplicationResyncStatus| {
            let resyncer = resyncer.clone();
            let options = options.clone();
            Box::pin(async move { resyncer.fold_result(&status, &options).await })
        }))
    }

    async fn fold_result(&self, status: &TargetReplicationResyncStatus, options: &ResyncOpts) {
        if self.inc_stats(status, options).await {
            let replication = &self.app.repl;
            replication.site_resync_metrics.update_metric(replication, status, &options.resync_id);
        }
    }
}

impl ReplicationResyncer {
    /// sendResyncResult delivers a worker's computed per-object result to ch,
    /// returning false if the run's context was canceled first.
    pub async fn send_resync_result(&self, ctx: &Ctx, ch: &tokio::sync::mpsc::Sender<TargetReplicationResyncStatus>, state: TargetReplicationResyncStatus) -> bool {
        tokio::select! {
            _ = ctx.cancelled() => {
                false
            }
            sent = ch.send(state) => {
                sent.is_ok()
            }
        }
    }
}

impl ReplicationResyncer {
    /// resyncBucket resyncs all qualifying objects as per replication rules for the target
    /// ARN
    pub async fn resync_bucket(self: &Arc<Self>, ctx: &Ctx, object_api: Arc<dyn ObjectLayer>, heal: bool, options: ResyncOpts) {
        let Some((ctx, cancel)) = self.register_resync(ctx, &options).await else {
            return;
        };
        let run = ResyncRun { resyncer: self.clone(), ctx, object_api, heal, options };
        run.execute(&cancel).await;
        // deferred #1
        cancel.cancel();
        let _g = self.rw_mutex.write().await;
        self.cancel_resyncs.lock().remove(&run.options);
    }

    /// start replication resync for the remote target ARN specified
    pub async fn start(self: &Arc<Self>, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>, options: ResyncOpts) -> Result<()> {
        if options.bucket.is_empty() {
            return Err(anyhow!("bucket name is empty"));
        }
        if options.arn.is_empty() {
            return Err(anyhow!("target ARN specified for resync is empty"));
        }
        self.check_target_arn(ctx, &options).await?;
        let _g = self.rw_mutex.write().await;
        let existing = self.status_map.lock().get(&options.bucket).cloned();
        let mut data = match existing {
            Some(data) => data,
            None => load_bucket_resync_metadata(ctx, &options.bucket, obj_api.clone()).await?,
        };
        // validate if resync is in progress for this arn
        let in_progress = data.targets_map.get(&options.arn).is_some_and(|state| state.resync_status == RESYNC_STARTED || state.resync_status == RESYNC_PENDING);
        if in_progress {
            return Err(anyhow!("Resync of bucket {} is already in progress for remote bucket {}", options.bucket, options.arn));
        }

        data.targets_map = data.clone_tgt_stats();
        data.targets_map.insert(options.arn.clone(), pending_resync_status(&options));
        save_resync_status(ctx, &options.bucket, &data, obj_api.clone()).await?;

        self.status_map.lock().insert(options.bucket.clone(), data);
        let resyncer = self.clone();
        tokio::spawn(async move { resyncer.resync_bucket(&GLOBAL_CONTEXT, obj_api, false, options).await });
        Ok(())
    }

    /// Fails when the target ARN is not in the replication config of the bucket.
    async fn check_target_arn(&self, ctx: &Ctx, options: &ResyncOpts) -> Result<()> {
        // Check if the current bucket has quota restrictions, if not skip it
        let Some(config) = get_replication_config(&self.app.buckets, ctx, &options.bucket).await? else {
            return Err(BucketReplicationConfigNotFound { bucket: options.bucket.clone(), ..Default::default() }.into());
        };
        let target_arns = config.filter_target_arns(&replication::ObjectOpts {
            op_type: replication::RESYNC_REPLICATION_TYPE,
            target_arn: options.arn.clone(),
            ..Default::default()
        });
        if target_arns.is_empty() {
            return Err(anyhow!("arn {} specified for resync not found in replication config", options.arn));
        }
        Ok(())
    }

    pub fn trace(&self, resync_id: &str, path: &str) -> Box<dyn Fn(i64, Option<&Error>) + Send + Sync> {
        let trace = ResyncTrace { host: self.app.host_ports(), app: self.app, resync_id: resync_id.to_string(), path: path.to_string(), started: std::time::Instant::now(), started_utc: utc_now() };
        Box::new(move |size: i64, err: Option<&Error>| trace.publish(size, err))
    }
}
