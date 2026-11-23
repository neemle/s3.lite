use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::internal::bucket::lifecycle;
use crate::pkg::workers;
use crate::domain::kernel::units;
use crate::pool_rebalance::random_rebalance::audit_log_rebalance;
use crate::pool_rebalance::constants::REBALANCE_METRIC_REBALANCE_REMOVE_OBJECT;
use crate::pool_rebalance::rebalance_entry_move::RebalanceEntryMove;

// RebalanceWalk moves the versions of the objects of one bucket out of one pool that is being rebalanced.
pub struct RebalanceWalk {
    pub(super) pools: Arc<ErasureServerPools>,
    pub(super) ctx: Ctx,
    pub(super) pool_idx: usize,
    pub(super) bucket: String,
    pub(super) policy: BucketPolicy,
    pub(super) workers: workers::Workers,
}

impl RebalanceWalk {
pub(super) async fn run(self: &Arc<Self>, pool: &Arc<ErasureSets>) -> Result<()> {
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
        if self.ctx.is_cancelled() {
            return Err(anyhow::Error::from(s3lite_ctx::CtxError::Canceled));
        }
        Ok(())
    }

// Lists the set once; every entry goes to a worker of its own.
    async fn list_set(self: &Arc<Self>, set: &Arc<ErasureObjects>, set_index: usize) {
        let callback: MetaCacheEntryCallback = {
            let (walk, set) = (self.clone(), set.clone());
            Arc::new(move |entry: MetaCacheEntry| Box::pin(walk.clone().spawn_entry(set.clone(), entry)))
        };
        match set.list_objects_to_rebalance(&self.ctx, &self.bucket, callback).await {
            Err(err) if !s3lite_ctx::is_canceled(&err) => {
                let set_name = units::ordinal(set_index + 1);
                rebalance_log_if(&self.ctx, Some(&anyhow!("listing objects from {set_name} set failed with {err}")), &[&format!("rebalance-listing-failed{set_name}")]);
            }
            _ => {}
        }
    }

// wk.Take(); go rebalanceEntry(entry)
    async fn spawn_entry(self: Arc<Self>, set: Arc<ErasureObjects>, entry: MetaCacheEntry) {
        self.workers.take().await;
        tokio::spawn(async move {
            self.rebalance_entry(&set, entry).await;
        });
    }

async fn rebalance_entry(&self, set: &ErasureObjects, entry: MetaCacheEntry) {
        self.move_entry(set, entry).await;
        // defer wk.Give()
        self.workers.give();
    }

async fn move_entry(&self, set: &ErasureObjects, entry: MetaCacheEntry) {
        let mut entry = entry;
        if entry.is_dir() {
            return;
        }

        // rebalance on poolIdx has reached its goal
        if self.pools.check_if_rebalance_done(self.pool_idx) {
            return;
        }

        let Ok(mut listed) = entry.file_info_versions(&self.bucket) else {
            return;
        };

        // We need a reversed order for rebalance,
        // to create the appropriate stack.
        VersionsSorter(&mut listed.versions).reverse();

        let mut moves = RebalanceEntryMove { walk: self, set, history: tokio::sync::Mutex::new(MigrationHistory::default()), candidates: Vec::new(), expired: Vec::new() };
        moves.move_versions(&listed.versions).await;

        // A skipped or failed sibling does not prevent retiring successful
        // moves. Cleanup still rechecks each candidate and its destination.
        if !moves.candidates.is_empty() {
            self.retire_entry(&entry, &moves).await;
        }
    }

// The ILM deletion that migration must handle before retiring the source copy of the version, or NoneAction.
    pub(super) async fn lifecycle_action(&self, version: &FileInfo, history: &tokio::sync::Mutex<MigrationHistory>) -> lifecycle::Action {
        let mut history = history.lock().await;
        let Some(evaluated) = self.policy.evaluate(&self.pools, &self.ctx, version, &mut history).await else {
            return lifecycle::NONE_ACTION;
        };
        let EvaluatedVersion { event, object_info, versioned } = evaluated;
        // A restored copy expires by its own deadline, in the pool
        // that holds the version; a rebalance does not remove it.
        // Such a version reads as remote and the walk leaves it, as
        // the decommission walk moves it: neither counts it as deleted.
        if event.action.delete_restored() {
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

async fn retire_entry(&self, entry: &MetaCacheEntry, moves: &RebalanceEntryMove<'_>) {
        let stop_fn = RebalanceMetrics {}.log(&self.pools.deps, REBALANCE_METRIC_REBALANCE_REMOVE_OBJECT, self.pool_idx, &[self.bucket.clone(), entry.name.clone()]);
        let moved = MovedVersions { object: ObjectRef::new(&self.bucket, &entry.name), source: self.pool_idx, versions: &moves.candidates };
        let err = self.pools.remove_moved_versions(&self.ctx, moved, &moves.expired).await.err();
        stop_fn(0, err.as_ref());
        audit_log_rebalance(self.pools.deps.host, &self.ctx, MovementAudit { api_name: "Rebalance:DeleteObject", bucket: &self.bucket, object: &entry.name, version_id: "" }, err.as_ref()).await;
        if err.is_some() {
            rebalance_log_if(&self.ctx, err.as_ref(), &[]);
        }
    }
}
