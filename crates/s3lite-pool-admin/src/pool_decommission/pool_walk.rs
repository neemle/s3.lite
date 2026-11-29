use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use rand::RngExt;
use crate::internal::bucket::lifecycle;
use crate::pkg::{env, workers};
use crate::domain::kernel::units;
use crate::pool_decommission::constants::ENV_DECOM_WORKERS;
use crate::pool_decommission::decommission_entry_move::DecommissionEntryMove;
use crate::pool_decommission::decom_metrics::DecomMetrics;
use crate::pool_decommission::decom_audit::audit_log_decom;
use crate::pool_decommission::movement_audit::MovementAudit;

#[cfg(test)]
#[path = "pool_walk_tests.rs"]
mod tests;

// PoolWalk moves the versions of the objects of one bucket out of one pool being decommissioned.
pub struct PoolWalk {
    pub(super) pools: Arc<ErasureServerPools>,
    pub(super) ctx: Ctx,
    pub(super) index: usize,
    pub(super) bucket: DecomBucketInfo,
    pub(super) policy: BucketPolicy,
    pub(super) workers: workers::Workers,
    // The snapshot versions that were verified absent from every online source drive.
    pub(super) removed: std::sync::atomic::AtomicI64,
    // The first error of that verification wins.
    pub(super) verify_err: parking_lot::Mutex<Option<Error>>,
}

impl PoolWalk {
pub(super) async fn new(pools: Arc<ErasureServerPools>, ctx: Ctx, index: usize, pool: &Arc<ErasureSets>, bucket_info: &DecomBucketInfo) -> Result<PoolWalk> {
        let mut worker_size = match env::get_int(ENV_DECOM_WORKERS, pool.sets.len() as i64) {
            Ok(size) => size as usize,
            Err(err) => {
                decom_log_if(&ctx, Some(&anyhow!("invalid workers value err: {}, defaulting to {}", err, pool.sets.len())), &[]);
                pool.sets.len()
            }
        };

        // Each decom worker needs one List() goroutine/worker
        // add that many extra workers.
        worker_size += pool.sets.len();

        let workers = workers::sized(worker_size);
        let policy = BucketPolicy::load(&pools, &ctx, &bucket_info.name).await?;
        Ok(PoolWalk {
            pools,
            ctx,
            index,
            bucket: bucket_info.clone(),
            policy,
            workers,
            removed: std::sync::atomic::AtomicI64::new(0),
            verify_err: parking_lot::Mutex::new(None),
        })
    }

pub(super) async fn run(self: &Arc<Self>, pool: &Arc<ErasureSets>) -> Result<i64> {
        for (set_index, set) in pool.sets.iter().enumerate() {
            self.workers.take().await;
            let (walk, set) = (self.clone(), set.clone());
            tokio::spawn(async move {
                walk.list_set(&set, set_index).await;
                // defer wk.Give()
                walk.workers.give();
            });
        }
        self.workers.wait().await;
        if let Some(err) = context_error(&self.ctx) {
            return Err(err);
        }
        match self.verify_err.lock().take() {
            Some(err) => Err(err),
            None => Ok(self.removed.load(std::sync::atomic::Ordering::SeqCst)),
        }
    }

// Lists the set until it is done; every entry goes to a worker of its own.
    async fn list_set(self: &Arc<Self>, set: &Arc<ErasureObjects>, set_index: usize) {
        let callback: MetaCacheEntryCallback = {
            let (walk, set) = (self.clone(), set.clone());
            Arc::new(move |entry: MetaCacheEntry| Box::pin(walk.clone().spawn_entry(set.clone(), entry)))
        };
        // We will perpetually retry listing if it fails, since we cannot
        // possibly give up in this matter
        while !context_canceled(&self.ctx) {
            match set.list_objects_to_decommission(&self.ctx, &self.bucket, callback.clone()).await {
                Ok(()) => return,
                Err(err) if s3lite_ctx::is_canceled(&err) || s3lite_errkit::has(&err, &StorageError::VolumeNotFound) => return,
                Err(err) if !self.wait_before_listing_again(set_index, &err).await => return,
                Err(_) => {}
            }
        }
    }

// wk.Take(); go decommissionEntry(entry)
    async fn spawn_entry(self: Arc<Self>, set: Arc<ErasureObjects>, entry: MetaCacheEntry) {
        self.workers.take().await;
        tokio::spawn(async move {
            self.decommission_entry(&set, entry).await;
        });
    }

// Waits for the retry of a failed listing; false when the context ends first.
    async fn wait_before_listing_again(&self, set_index: usize, err: &Error) -> bool {
        let set_name = units::ordinal((set_index + 1) as i64);
        let retry_dur = Duration::from_secs_f64(rand::rng().random::<f64>() * 5.0);
        decom_log_once_if(&self.ctx, Some(&anyhow!("listing objects from {set_name} set failed with {err}, retrying in {retry_dur:?}")), &format!("decom-listing-failed{set_name}"), &[]);
        tokio::select! {
            _ = self.ctx.cancelled() => false,
            _ = tokio::time::sleep(retry_dur) => true,
        }
    }

async fn decommission_entry(&self, set: &ErasureObjects, entry: MetaCacheEntry) {
        self.move_entry(set, entry).await;
        // defer wk.Give()
        self.workers.give();
    }

async fn move_entry(&self, set: &ErasureObjects, entry: MetaCacheEntry) {
        let mut entry = entry;
        if entry.is_dir() {
            return;
        }
        let Ok(mut listed) = entry.file_info_versions(&self.bucket.name) else {
            return;
        };

        // We need a reversed order for decommissioning,
        // to create the appropriate stack.
        VersionsSorter(&mut listed.versions).reverse();

        let mut moves = DecommissionEntryMove { walk: self, set, history: tokio::sync::Mutex::new(MigrationHistory::default()), candidates: Vec::new(), expired: Vec::new() };
        moves.move_versions(&listed.versions).await;
        self.retire_entry(&entry, &listed, &moves).await;
        self.track_progress(&entry).await;
    }

pub(super) async fn count_item(&self, size: i64, failed: bool) {
        let _guard = self.pools.pool_meta_mutex.write().await;
        self.pools.pool_meta.write().count_item(self.index, size, failed);
    }

// The ILM deletion that migration must handle before retiring the source copy of the version, or NoneAction.
    pub(super) async fn lifecycle_action(&self, version: &FileInfo, history: &tokio::sync::Mutex<MigrationHistory>) -> lifecycle::Action {
        let mut history = history.lock().await;
        let Some(evaluated) = self.policy.evaluate(&self.pools, &self.ctx, version, &mut history).await else {
            return lifecycle::NONE_ACTION;
        };
        let EvaluatedVersion { event, object_info, versioned } = evaluated;
        if event.action.delete_restored() {
            // A restored copy past its deadline is removed now, before the
            // version moves, as the scanner would. When that removal is
            // refused, the version moves like any other, with its tier
            // metadata and its deadline, and the scanner of the pool that
            // holds it then removes the copy. A version the walk neither
            // moves nor expires leaves the key behind, and fails it.
            apply_expiry_on_transitioned_object(self.pools.deps.app, &self.ctx, self.pools.clone(), object_info, new_lifecycle_audit_event(LC_EVENT_SRC_DECOM, event)).await;
            return lifecycle::NONE_ACTION;
        }
        // Expiring the latest version of a versioned bucket only puts
        // a delete marker on top of it. The version itself survives as
        // a noncurrent version and has to be moved like any other. The
        // scanner applies the expiry once it lives in another pool.
        if event.action == lifecycle::DELETE_ACTION && versioned {
            return lifecycle::NONE_ACTION;
        }
        // Another pool holds versions with which the rule does not
        // apply. The version moves like any other.
        if event.action.delete() && !self.pools.migration_expiry_applies(&self.ctx, &object_info, &event, &mut history).await {
            return lifecycle::NONE_ACTION;
        }
        if event.action.delete() {
            return event.action;
        }
        lifecycle::NONE_ACTION
    }

// Retire only successful moves and eligible expiries. A concurrently
    // deleted or failed sibling must not strand the successful copies.
    // Skipped versions are checked for absence, never purged here.
    async fn retire_entry(&self, entry: &MetaCacheEntry, listed: &FileInfoVersions, moves: &DecommissionEntryMove<'_>) {
        let (bucket, ctx) = (self.bucket.name.as_str(), &self.ctx);
        let stop_fn = DecomMetrics {}.log(&self.pools.deps, DECOM_METRIC_DECOMMISSION_REMOVE_OBJECT, self.index, &[bucket.to_string(), entry.name.clone()]);
        let object = ObjectRef::new(bucket, &entry.name);
        let retired = MovedVersions { object, source: self.index, versions: &moves.candidates };
        let mut err = self.pools.retire_moved_versions(ctx, retired, &moves.expired).await.err();
        if err.is_none() {
            err = self.pools.remove_free_versions(ctx, object, &listed.free_versions).await.err();
        }
        // One metadata-only read of each source drive per entry, regardless
        // of its version count. No read error can become progress or trigger
        // another walk; leave the bucket queued for an explicit retry.
        let mut snapshot: Vec<FileInfo> = listed.versions.clone();
        snapshot.extend(listed.free_versions.iter().cloned());
        match self.pools.count_absent_migration_versions(ctx, MovedVersions { object, source: self.index, versions: &snapshot }).await {
            Ok(absent) => {
                self.removed.fetch_add(absent as i64, std::sync::atomic::Ordering::SeqCst);
            }
            Err(count_err) => self.record_unverified(entry, count_err, &mut err),
        }
        stop_fn(0, err.as_ref());
        audit_log_decom(self.pools.deps.host, ctx, MovementAudit { api_name: "DecomDeleteObject", bucket, object: &entry.name, version_id: "" }, err.as_ref()).await;
        if err.is_some() {
            decom_log_if(ctx, err.as_ref(), &[]);
        }
    }

// The disposable usage cache is also excluded by the final
    // verification. Its unreadability still never counts as progress.
    fn record_unverified(&self, entry: &MetaCacheEntry, count_err: Error, err: &mut Option<Error>) {
        if self.bucket.name == self.pools.sys().meta() && entry.name.contains(DATA_USAGE_CACHE_NAME) {
            return;
        }
        let count_err = s3lite_errkit::Shared::new(count_err);
        // verifyOnce.Do(func() { verifyErr = countErr })
        self.verify_err.lock().get_or_insert_with(|| count_err.error());
        if err.is_none() {
            *err = Some(count_err.error());
        }
    }

async fn track_progress(&self, entry: &MetaCacheEntry) {
        let pools = &self.pools;
        let _guard = pools.pool_meta_mutex.write().await;
        // TODO(port): Go mutates z.poolMeta in place under the lock; here a snapshot is updated and stored back
        let mut meta = pools.pool_meta.read().clone();
        meta.track_current_bucket_object(self.index, &self.bucket.name, &entry.name);
        let updated = meta.update_after(&self.ctx, self.index, &pools.server_pools, Duration::from_secs(30)).await;
        *pools.pool_meta.write() = meta;
        decom_log_if(&self.ctx, updated.as_ref().err(), &[]);
        if updated.is_ok_and(|persisted| persisted) {
            pools.deps.notify.notification_sys.reload_pool_meta(&self.ctx).await;
        }
    }
}
