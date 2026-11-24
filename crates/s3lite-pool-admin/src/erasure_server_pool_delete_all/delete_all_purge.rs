use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use crate::erasure_server_pool_delete_all::constants::DELETE_ALL_BUDGET;
use crate::erasure_server_pool_delete_all::delete_all_budget_t::DeleteAllBudgetT;
use crate::erasure_server_pool_delete_all::delete_all_version::DeleteAllVersion;
use crate::erasure_server_pool_delete_all::copies_delete::{delete_all_approved, delete_all_refuses};
use crate::erasure_server_pool_delete_all::pool_drives::PoolDrives;
use crate::erasure_server_pool_delete_all::delete_all_writes::DeleteAllWrites;
use crate::erasure_server_pool_delete_all::delete_all_check::DeleteAllCheck;

// DeleteAllPurge deletes every version of one object under the object lock that the caller holds.
pub struct DeleteAllPurge<'a> {
    pub(super) pools: &'a ErasureServerPools,
    pub(super) ctx: &'a Ctx,
    pub(super) object: ObjectRef<'a>,
    // The decoded name of the object.
    pub(super) name: String,
    pub(super) options: &'a ObjectOptions,
    pub(super) result: Arc<parking_lot::Mutex<DeleteAllResult>>,
}

impl DeleteAllPurge<'_> {
pub(super) async fn run(&self) -> Result<ObjectInfo> {
        let start = std::time::Instant::now();
        self.purge(start).await.map_err(|err| self.fail(err))
    }

fn fail(&self, err: Error) -> Error {
        // A history refused for metadata that did not decode: queue a heal
        // of each version the drives show, as deleteAllDrives does for a
        // drive it checks, so that a later attempt finds the key whole. The
        // purge remains refused.
        if let Some(undecodable) = s3lite_errkit::find::<_, UndecodableHistory>(&err) {
            for id in &undecodable.ids {
                self.pools.deps.heal.add_partial_op(PartialOperation {
                    bucket: self.object.bucket.to_string(),
                    object: self.object.object.to_string(),
                    version_id: id.clone(),
                    queued: Timestamp::now(),
                    ..Default::default()
                });
            }
        }
        if is_err_read_quorum(&err) {
            return Error::new(InsufficientWriteQuorum { ..Default::default() });
        }
        err
    }

async fn purge(&self, start: std::time::Instant) -> Result<ObjectInfo> {
        let lock_enabled = self.pools.deps.buckets.bucket_object_lock_sys.get_value(self.object.bucket).await?.lock_enabled;
        let approved = self.approved_versions().await?;
        let history = self.confirmed_history(&approved).await?;
        if history.is_empty() {
            self.result.lock().complete = true;
            return Ok(ObjectInfo { bucket: self.object.bucket.to_string(), name: self.name.clone(), ..Default::default() });
        }
        if let Some(latest) = &self.options.delete_all_latest
            && !latest.matches(&history[0].copies[0].fi)
        {
            return Err(anyhow::Error::new(DeleteAllError::DeleteAllChanged));
        }
        self.record_latest(&history, &approved).await;

        // Check every write before deleting any: the accepted revisions, then
        // every revision on every drive that the purge will delete on.
        let (ids, mut writes) = self.check_writes(&history, lock_enabled)?;
        let drives = self.read_drives(&ids, lock_enabled, &mut writes).await?;
        self.authorize(writes.as_ref()).await?;

        // Delete the oldest version first. The latest one is the last and is
        // only reached once every older one is gone from every pool.
        self.delete_versions(&history, &drives, start).await?;
        let mut result = self.result.lock();
        result.complete = true;
        Ok(result.latest.clone())
    }

// Decide.
    async fn approved_versions(&self) -> Result<Vec<ObjectInfo>> {
        if !self.options.expiration.expire {
            return Ok(Vec::new());
        }
        let mut all = LifecycleAllPools::load(self.pools, self.ctx, self.object.bucket, self.object.object).await;
        if all.err.is_some() || !all.versions.is_empty() {
            all.expiry_applies(self.object.bucket, self.object.object, &ObjectOptions { delete_prefix: true, ..Default::default() }).map_err(|err| {
                // The history refused, not the rule: fail with it, which
                // callers see as the same write quorum error.
                all.err.take().map_or(err, |history_err| history_err.error())
            })?;
        }
        Ok(all.versions)
    }

// The placement of the approved versions. This read may only confirm
    // them: whatever differs from the approval refuses the key.
    async fn confirmed_history(&self, approved: &[ObjectInfo]) -> Result<Vec<DeleteAllVersion>> {
        let history = self.pools.delete_all_history(self.ctx, self.object.bucket, self.object.object).await?;
        if self.options.expiration.expire && !delete_all_approved(&history, approved) {
            return Err(Error::new(InsufficientWriteQuorum { ..Default::default() }));
        }
        Ok(history)
    }

async fn record_latest(&self, history: &[DeleteAllVersion], approved: &[ObjectInfo]) {
        let mut latest = if self.options.expiration.expire {
            approved[0].clone()
        } else {
            let versioning = self.pools.deps.buckets.bucket_versioning_sys.get_value(self.object.bucket).await.ok();
            history[0].copies[0].fi.to_object_info(&NoDecrypter, self.object.bucket, self.object.object, versioning.as_ref().is_some_and(|versioning| versioning.versioned(&self.name)))
        };
        latest.bucket = self.object.bucket.to_string();
        latest.name = self.name.clone();
        self.result.lock().latest = latest;
    }

// Returns the version IDs of the history and, for a batch expiry, the writes that it deletes.
    fn check_writes(&self, history: &[DeleteAllVersion], lock_enabled: bool) -> Result<(HashSet<String>, Option<DeleteAllWrites>)> {
        let mut ids: HashSet<String> = HashSet::with_capacity(history.len());
        for version in history {
            ids.insert(version.id.clone());
            for copy in &version.copies {
                delete_all_refuses(self.ctx, self.object.bucket, self.object.object, &copy.fi, lock_enabled)?;
            }
        }
        // A batch expiry deletes as its submitter: every write it is about to
        // delete, the accepted copies and every revision a drive holds, must be
        // allowed with the version ID and tags it has now.
        let writes = self.options.delete_all_authorize.as_ref().map(|_| {
            let mut writes = DeleteAllWrites { bucket: self.object.bucket.to_string(), name: self.name.clone(), seen: HashSet::with_capacity(history.len()), versions: Vec::new() };
            for copy in history.iter().flat_map(|version| &version.copies) {
                writes.add(&copy.fi);
            }
            writes
        });
        Ok((ids, writes))
    }

async fn read_drives(&self, ids: &HashSet<String>, lock_enabled: bool, writes: &mut Option<DeleteAllWrites>) -> Result<Vec<PoolDrives>> {
        let check = DeleteAllCheck { ctx: self.ctx, object: self.object, ids, lock_enabled };
        let mut drives: Vec<PoolDrives> = Vec::with_capacity(self.pools.server_pools.len());
        for pool in &self.pools.server_pools {
            drives.push(pool.get_hashed_set(self.object.object).delete_all_drives(check, writes).await?);
        }
        Ok(drives)
    }

async fn authorize(&self, writes: Option<&DeleteAllWrites>) -> Result<()> {
        match (&self.options.delete_all_authorize, writes) {
            (Some(authorize), Some(writes)) => authorize(writes.versions.clone()).await,
            _ => Ok(()),
        }
    }

async fn delete_versions(&self, history: &[DeleteAllVersion], drives: &[PoolDrives], start: std::time::Instant) -> Result<()> {
        for version in history.iter().rev() {
            if let Some(err) = context_error(self.ctx) {
                return Err(err);
            }
            self.check_budget(start)?;
            self.result.lock().started = true;
            self.pools.delete_all_copies(self.ctx, self.object, version, drives).await?;
            let mut result = self.result.lock();
            result.removed += 1;
            if version.copies[0].fi.deleted {
                result.markers += 1;
            }
        }
        Ok(())
    }

fn check_budget(&self, start: std::time::Instant) -> Result<()> {
        if budget_spent(self.result.lock().removed, start.elapsed(), &DELETE_ALL_BUDGET) {
            return Err(anyhow::Error::new(DeleteAllError::DeleteAllBudget));
        }
        Ok(())
    }
}

// Whether a purge that removed `removed` versions in `elapsed` has used up its budget.
pub(super) fn budget_spent(removed: usize, elapsed: Duration, budget: &DeleteAllBudgetT) -> bool {
    removed >= budget.versions || elapsed >= budget.duration
}
