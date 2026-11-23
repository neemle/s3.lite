use crate::{ItemOrErr, ObjectInfo, batch_listing_error, batch_log_if, batch_resume_after};
use anyhow::anyhow;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use s3lite_ctx::Ctx;
use std::sync::atomic::Ordering;
use tokio::sync::mpsc;
use crate::batch_expire::constants::EXPIRE_BATCH_SIZE;
use crate::batch_expire::expire_obj_info::ExpireObjInfo;
use crate::batch_expire::expire_run::ExpireRun;
use crate::batch_expire::walk_end::WalkEnd;

/// Groups the versions a walk lists into the batches the expire workers take. A batch is sent between keys only, so that
/// it holds all the versions of its keys and its last key is done with it.
pub(super) struct ExpireBatcher<'run> {
    pub(super) run: &'run ExpireRun,
    pub(super) batches: mpsc::Sender<Vec<ExpireObjInfo>>,
    pub(super) now: Timestamp,
    pub(super) pending: Vec<ExpireObjInfo>,
    pub(super) delete_markers: HashMap<String, i64>,
    /// The key whose latest version matched a rule last, with the versions of it that the rule retains and the versions
    /// of it seen so far.
    pub(super) key: String,
    pub(super) retain_versions: i64,
    pub(super) versions_seen: i64,
    pub(super) stopped: bool,
}

impl<'run> ExpireBatcher<'run> {
pub(super) fn new(run: &'run ExpireRun, batches: mpsc::Sender<Vec<ExpireObjInfo>>) -> Self {
        ExpireBatcher {
            run,
            batches,
            now: Timestamp::now(),
            pending: Vec::new(),
            delete_markers: HashMap::new(),
            key: String::new(),
            retain_versions: 0,
            versions_seen: 0,
            stopped: false,
        }
    }

/// Batches the versions of `results` until the walk ends, then sends the rest if the run is still going.
    pub(super) async fn collect(mut self, mut results: mpsc::Receiver<ItemOrErr<ObjectInfo>>, walk_ctx: &Ctx) -> WalkEnd {
        let walk_end = self.consume(&mut results, walk_ctx).await;
        if !self.run.ctx.is_cancelled() {
            self.run.walk_done.store(!walk_end.failed, Ordering::SeqCst);
            self.key_finished().await;
            self.send_rest().await;
        }
        walk_end
    }

async fn consume(&mut self, results: &mut mpsc::Receiver<ItemOrErr<ObjectInfo>>, walk_ctx: &Ctx) -> WalkEnd {
        while let Some(result) = self.next_result(results).await {
            if let Some(error) = result.err {
                batch_log_if(&self.run.ctx, &error, &[]);
                walk_ctx.cancel();
                return WalkEnd { failed: true, listing_error: batch_listing_error(error) };
            }
            self.add(result.item).await;
            if self.stopped {
                break;
            }
        }
        WalkEnd::default()
    }

async fn next_result(&self, results: &mut mpsc::Receiver<ItemOrErr<ObjectInfo>>) -> Option<ItemOrErr<ObjectInfo>> {
        tokio::select! {
            result = results.recv() => result,
            () = self.run.ctx.cancelled() => None,
        }
    }

async fn add(&mut self, version: ObjectInfo) {
        if !batch_resume_after(&self.run.resume_after, &version.name) {
            // Completed by the run that set the cursor.
            return;
        }
        if version.delete_marker {
            *self.delete_markers.entry(version.name.clone()).or_insert(0) += 1;
        }
        if version.is_latest {
            self.add_latest(version).await;
        } else {
            self.add_older(version).await;
        }
    }

/// Applies the first rule that matches the latest version of a key, to find the expiry actions.
    async fn add_latest(&mut self, version: ObjectInfo) {
        let Some(rule) = self.run.expire.rules.iter().find(|rule| rule.matches(&version, self.now)) else {
            return;
        };
        let retain_versions = rule.purge.retain_versions;
        if self.key != version.name {
            self.key_finished().await;
        }
        self.key = version.name.clone();
        self.retain_versions = retain_versions;
        self.versions_seen = 1;
        // Include the latest version
        if retain_versions == 0 {
            self.pending.push(ExpireObjInfo { object_info: version, expire_all: true, ..Default::default() });
            return;
        }
        self.add_unless_retained(version);
    }

async fn add_older(&mut self, version: ObjectInfo) {
        if self.key != version.name {
            self.key_finished().await;
            // a file switched with no LatestVersion, logging it
            batch_log_if(&self.run.ctx, anyhow!("skipping object {}, no latest version found", version.name), &[]);
            return;
        }
        if self.retain_versions == 0 {
            // including latest version in the batch suffices, skipping other versions
            return;
        }
        self.versions_seen += 1;
        self.add_unless_retained(version);
    }

fn add_unless_retained(&mut self, version: ObjectInfo) {
        if self.versions_seen > self.retain_versions {
            self.pending.push(ExpireObjInfo { object_info: version, ..Default::default() });
        }
    }

/// Called when the versions of a key end: sets the count of delete markers of the key, and sends the pending versions
    /// once there are enough of them.
    async fn key_finished(&mut self) {
        if let Some(last) = self.pending.last_mut()
            && last.expire_all
        {
            last.delete_marker_count = self.delete_markers.remove(&last.name).unwrap_or(0);
        }
        if self.pending.len() > EXPIRE_BATCH_SIZE {
            self.send_pending().await;
        }
    }

async fn send_pending(&mut self) {
        let batch = std::mem::take(&mut self.pending);
        tokio::select! {
            _ = self.batches.send(batch) => {}
            () = self.run.ctx.cancelled() => self.stopped = true,
        }
    }

/// Sends any remaining versions downstream.
    async fn send_rest(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let rest = std::mem::take(&mut self.pending);
        tokio::select! {
            () = self.run.ctx.cancelled() => {}
            _ = self.batches.send(rest) => {}
        }
    }
}
