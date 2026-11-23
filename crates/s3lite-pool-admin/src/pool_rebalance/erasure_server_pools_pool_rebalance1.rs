use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::pool_rebalance::random_rebalance::random_save_interval;
use crate::pool_rebalance::constants::{REBALANCE_METRIC_REBALANCE_BUCKET, REBALANCE_METRIC_SAVE_METADATA, REBAL_SAVE_STATS};

/// Methods of `ErasureServerPools` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureServerPoolsPoolRebalance1 {
    async fn rebalance_is_started(&self, ctx: &Ctx) -> bool;
    async fn rebalance_buckets(self: &Arc<Self>, ctx: &Ctx, pool_idx: usize) -> Result<()>;
    // Rebalances the buckets of the pool one after the other, until none is left or the goal is reached.
    async fn rebalance_pending_buckets(self: &Arc<Self>, ctx: &Ctx, pool_idx: usize) -> std::result::Result<(), s3lite_errkit::Shared>;
    async fn rebalance_next_bucket(self: &Arc<Self>, ctx: &Ctx, bucket: &str, pool_idx: usize) -> std::result::Result<(), s3lite_errkit::Shared>;
    // Update rebalance.bin periodically once every 5-10s, chosen randomly
    // to avoid multiple pool leaders herding to update around the same
    // time; once more when the rebalance ends.
    async fn save_stats_until_done(self: Arc<Self>, pool_idx: usize, done_rx: tokio::sync::mpsc::Receiver<Option<Error>>);
    // Records the final status of the pool in the rebalance metadata and returns what the save is traced as.
    async fn record_rebalance_end(&self, pool_idx: usize, rebal_err: Option<Error>) -> String;
    async fn save_stats_once(&self, pool_idx: usize, trace_msg: &str, notify: bool);
    fn check_if_rebalance_done(&self, pool_idx: usize) -> bool;
}

impl ErasureServerPoolsPoolRebalance1 for ErasureServerPools {
    async fn rebalance_is_started(&self, ctx: &Ctx) -> bool {
        let _ = self.load_rebalance_meta(ctx).await;
        let _guard = self.rebal_mu.read().await;

        let guard = self.rebal_meta.read();
        let Some(meta) = guard.as_ref() else { return false };
        if !meta.stopped_at.is_zero() {
            return false;
        }
        meta.pool_stats.iter().any(|stats| {
            let stats = stats.as_ref().unwrap();
            stats.participating && stats.info.status != REBAL_COMPLETED
        })
    }

    async fn rebalance_buckets(self: &Arc<Self>, ctx: &Ctx, pool_idx: usize) -> Result<()> {
        if ctx.is_cancelled() {
            return Err(anyhow::Error::from(s3lite_ctx::CtxError::Canceled));
        }
        let (done_ch, done_rx) = tokio::sync::mpsc::channel::<Option<Error>>(1);
        // defer xioutil.SafeClose(doneCh) -- sender dropped when this function returns

        // Save rebalance.bin periodically.
        tokio::spawn(self.clone().save_stats_until_done(pool_idx, done_rx));

        let result = self.rebalance_pending_buckets(ctx, pool_idx).await;
        if let Err(failure) = &result {
            let _ = done_ch.send(Some(failure.error())).await;
        }
        result.map_err(|failure| failure.error())
    }

    // Rebalances the buckets of the pool one after the other, until none is left or the goal is reached.
    async fn rebalance_pending_buckets(self: &Arc<Self>, ctx: &Ctx, pool_idx: usize) -> std::result::Result<(), s3lite_errkit::Shared> {
        let canceled = || s3lite_errkit::Shared::new(anyhow::Error::from(s3lite_ctx::CtxError::Canceled));
        rebalance_log_event(ctx, format!("Pool {} rebalancing is started", pool_idx + 1), &[]);

        loop {
            if ctx.is_cancelled() {
                return Err(canceled());
            }

            let (bucket, found) = self.next_rebal_bucket(pool_idx);
            if !found {
                // no more buckets to rebalance or target free_space/capacity reached
                break;
            }
            self.rebalance_next_bucket(ctx, &bucket, pool_idx).await?;
        }

        if ctx.is_cancelled() {
            return Err(canceled());
        }
        rebalance_log_event(&GLOBAL_CONTEXT, format!("Pool {} rebalancing is done", pool_idx + 1), &[]);

        Ok(())
    }

    async fn rebalance_next_bucket(self: &Arc<Self>, ctx: &Ctx, bucket: &str, pool_idx: usize) -> std::result::Result<(), s3lite_errkit::Shared> {
        let stop_fn = RebalanceMetrics {}.log(&self.deps, REBALANCE_METRIC_REBALANCE_BUCKET, pool_idx, &[bucket.to_string()]);
        if let Err(err) = self.rebalance_bucket(ctx, bucket, pool_idx).await {
            stop_fn(0, Some(&err));
            if s3lite_errkit::has(&err, &PeerError::ServerNotInitialized) || s3lite_errkit::has(&err, &BucketMetadataError::BucketMetadataNotInitialized) {
                // the bucket stays pending and is tried again
                return Ok(());
            }
            rebalance_log_if(&GLOBAL_CONTEXT, Some(&err), &[]);
            return Err(s3lite_errkit::Shared::new(err));
        }
        stop_fn(0, None);
        self.bucket_rebalance_done(bucket, pool_idx);
        Ok(())
    }

    // Update rebalance.bin periodically once every 5-10s, chosen randomly
    // to avoid multiple pool leaders herding to update around the same
    // time; once more when the rebalance ends.
    async fn save_stats_until_done(self: Arc<Self>, pool_idx: usize, mut done_rx: tokio::sync::mpsc::Receiver<Option<Error>>) {
        let timer = tokio::time::sleep(random_save_interval());
        tokio::pin!(timer);

        loop {
            // if status changed, notify nodes to reload rebalance metadata
            let (quit, trace_msg) = tokio::select! {
                // a closed channel yields the zero value (nil error) in Go
                rebal_err = done_rx.recv() => (true, self.record_rebalance_end(pool_idx, rebal_err.flatten()).await),
                _ = &mut timer => (false, format!("saved at {}", self.deps.clock.now())),
            };
            self.save_stats_once(pool_idx, &trace_msg, quit).await;
            if quit {
                return;
            }

            timer.as_mut().reset(tokio::time::Instant::now() + random_save_interval());
        }
    }

    // Records the final status of the pool in the rebalance metadata and returns what the save is traced as.
    async fn record_rebalance_end(&self, pool_idx: usize, rebal_err: Option<Error>) -> String {
        let now = self.deps.clock.now();
        let (status, trace_msg) = match &rebal_err {
            Some(err) if s3lite_ctx::is_canceled(err) => (REBAL_STOPPED, format!("stopped at {now}")),
            None => (REBAL_COMPLETED, format!("completed at {now}")),
            Some(err) => (REBAL_FAILED, format!("stopped at {now} with err: {err}")),
        };

        let _guard = self.rebal_mu.write().await;
        let mut guard = self.rebal_meta.write();
        let stats = guard.as_mut().unwrap().pool_stats[pool_idx].as_mut().unwrap();
        stats.info.status = status;
        stats.info.end_time = now;
        trace_msg
    }

    async fn save_stats_once(&self, pool_idx: usize, trace_msg: &str, notify: bool) {
        let stop_fn = RebalanceMetrics {}.log(&self.deps, REBALANCE_METRIC_SAVE_METADATA, pool_idx, &[trace_msg.to_string()]);
        let saved = self.save_rebalance_stats(&GLOBAL_CONTEXT, pool_idx, REBAL_SAVE_STATS).await;
        stop_fn(0, saved.as_ref().err());
        if saved.is_ok() && notify {
            self.deps.notify.notification_sys.load_rebalance_meta(&GLOBAL_CONTEXT, false).await;
        }
        rebalance_log_if(&GLOBAL_CONTEXT, saved.as_ref().err(), &[]);
    }

    fn check_if_rebalance_done(&self, pool_idx: usize) -> bool {
        let mut guard = self.rebal_meta.write();

        // check if enough objects have been rebalanced
        let meta = guard.as_mut().unwrap();
        let percent_free_goal = meta.percent_free_goal;
        let pool_stats = meta.pool_stats[pool_idx].as_ref().unwrap();
        if pool_stats.info.status == REBAL_COMPLETED {
            return true;
        }

        let percent_free = (pool_stats.init_free_space + pool_stats.bytes) as f64 / pool_stats.init_capacity as f64;
        // Mark pool rebalance as done if within 5% from PercentFreeGoal.
        let diff = (percent_free - percent_free_goal).abs();
        if diff <= 0.05 {
            let stats = meta.pool_stats[pool_idx].as_mut().unwrap();
            stats.info.status = REBAL_COMPLETED;
            stats.info.end_time = self.deps.clock.now();
            return true;
        }

        false
    }
}
