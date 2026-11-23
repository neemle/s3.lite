use crate::batch_ports::BatchSlots;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use crate::{
    BatchRun, BucketPrefix, GLOBAL_CONTEXT, ItemOrErr, ObjectInfo, WALK_VERSIONS_SORT_DESC,
    WalkOptions, batch_canonical_prefixes, batch_listing_error, batch_log_if,
    is_batch_job_unavailable, is_err_bucket_not_found,
};
use anyhow::anyhow;
use std::time::Duration;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use crate::batch_expire::expire_run::ExpireRun;
use crate::batch_expire::walk_end::WalkEnd;
use crate::batch_expire::expire_batcher::ExpireBatcher;

impl ExpireRun {
/// Walks the bucket, expires what the rules match and settles the state of the job.
    pub(super) async fn execute(self: &Arc<Self>) -> Result<()> {
        let walk_ctx = self.ctx.child();
        let (results_tx, results) = mpsc::channel(self.worker_count);
        tokio::spawn(self.clone().walk_prefixes(walk_ctx.clone(), results_tx));
        let saver_quit = CancellationToken::new();
        let saver = tokio::spawn(self.clone().save_periodically(saver_quit.clone()));
        let (batches_tx, batches_rx) = mpsc::channel(self.worker_count);
        let expirer = tokio::spawn(self.clone().expire_batches(batches_rx));
        let walk_end = ExpireBatcher::new(self, batches_tx).collect(results, &walk_ctx).await;
        let _ = expirer.await; // waits for the expire task to complete
        self.workers.wait().await; // waits for all expire workers to retire
        // Persist the final state once the saver has stopped, so that its last
        // save cannot overwrite it.
        saver_quit.cancel();
        let _ = saver.await;
        self.settle(walk_end).await
    }

// The walk stops at a listing failure: work after it is left to a later
    // run, so the cursor cannot move past what was not listed.
    //
    // One ascending walk over disjoint prefixes, which the cursor describes.
    pub(super) async fn walk_prefixes(self: Arc<Self>, walk_ctx: Ctx, results_tx: mpsc::Sender<ItemOrErr<ObjectInfo>>) {
        for prefix in batch_canonical_prefixes(&self.expire.prefix.prefixes()) {
            if walk_ctx.is_cancelled() || !self.walk_prefix(&walk_ctx, &prefix, &results_tx).await {
                return;
            }
        }
    }

/// Lists the versions under one prefix into `results_tx`; false when the listing failed.
    pub(super) async fn walk_prefix(&self, walk_ctx: &Ctx, prefix: &str, results_tx: &mpsc::Sender<ItemOrErr<ObjectInfo>>) -> bool {
        let (prefix_tx, mut prefix_results) = mpsc::channel::<ItemOrErr<ObjectInfo>>(self.worker_count);
        let options = WalkOptions {
            marker: self.resume_after.clone(),
            latest_only: false, // we need to visit all versions of the object to implement purge: retainVersions
            versions_sort: WALK_VERSIONS_SORT_DESC,
            ..Default::default()
        };
        if let Err(error) = self.api.walk(walk_ctx, BucketPrefix::new(&self.expire.bucket, prefix), prefix_tx, options).await {
            if !walk_ctx.is_cancelled() {
                self.ctx.cancel_with_cause(batch_listing_error(error));
            }
            return false;
        }
        while let Some(result) = prefix_results.recv().await {
            tokio::select! {
                _ = results_tx.send(result) => {}
                () = walk_ctx.cancelled() => {
                    // Stopped: let the walk end without a reader.
                }
            }
        }
        true
    }

// Periodically saves the in-memory state of the job.
    pub(super) async fn save_periodically(self: Arc<Self>, quit: CancellationToken) {
        let mut save_ticker = tokio::time::interval_at(tokio::time::Instant::now() + Duration::from_secs(10), Duration::from_secs(10));
        loop {
            let quitting = tokio::select! {
                _ = save_ticker.tick() => false,
                () = self.ctx.cancelled() => true,
                () = quit.cancelled() => true,
            };
            // save immediately if we are quitting
            self.persist(if quitting { Duration::ZERO } else { Duration::from_secs(60) }).await;
            if quitting {
                return;
            }
        }
    }

/// Saves the state of the job under a context of its own, which the end of the run does not cancel.
    pub(super) async fn persist(&self, after: Duration) {
        let save_ctx = Ctx::from(GLOBAL_CONTEXT.to_token());
        let saved = tokio::time::timeout(Duration::from_secs(30), self.info.get().update_after(&save_ctx, &*self.api, after, &self.job)).await;
        match saved {
            Ok(Err(error)) => batch_log_if(&save_ctx, error, &[]),
            Err(_) => batch_log_if(&save_ctx, anyhow!("context deadline exceeded"), &[]),
            Ok(Ok(())) => {}
        }
        save_ctx.cancel();
    }

/// Records how the run ended: stopped before the end of the walk, or complete.
    pub(super) async fn settle(&self, walk: WalkEnd) -> Result<()> {
        let refused = self.info.get().refused();
        if let Some(cause) = self.ctx.cause_err().or(walk.listing_error)
            && !refused
        {
            return self.stop_early(cause).await;
        }
        self.mark_outcome(refused, walk.failed);
        self.app.batch.job_metrics().save(&self.job.id, self.info.get());
        self.persist(Duration::ZERO).await;
        // Notify expire jobs final status to the configured endpoint
        let buffer = serde_json::to_vec(&*self.info.get()).unwrap_or_default();
        if let Err(err) = self.expire.notify(&self.app.repl, &Ctx::default(), buffer).await {
            batch_log_if(&Ctx::default(), anyhow!("unable to notify {err}"), &[]);
        }
        Ok(())
    }

/// Settles a run that stopped before the end of the walk, for `cause`.
    pub(super) async fn stop_early(&self, cause: Error) -> Result<()> {
        if is_batch_job_unavailable(&cause) {
            return self.info.get().save_paused(self.app, BatchRun { ctx: &self.ctx, api: &*self.api, job: &self.job }, cause).await;
        }
        if is_err_bucket_not_found(&cause) {
            let lock = self.info.get().mu.clone();
            let _guard = lock.write();
            self.info.get().failed = true;
        }
        self.persist(Duration::ZERO).await;
        self.app.batch.job_metrics().save(&self.job.id, self.info.get());
        Err(cause)
    }

pub(super) fn mark_outcome(&self, refused: bool, walk_failed: bool) {
        let lock = self.info.get().mu.clone();
        let _guard = lock.write();
        let items_failed = self.info.get().expire_failures();
        self.info.get().complete = !refused && !walk_failed && !items_failed;
        self.info.get().failed = refused || walk_failed || items_failed;
    }
}
