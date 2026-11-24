use crate::prelude::*;
use crate::*;
use crate::internal::bucket::lifecycle;
use crate::pool_rebalance::random_rebalance::audit_log_rebalance;
use crate::pool_rebalance::constants::REBALANCE_METRIC_REBALANCE_OBJECT;
use crate::pool_rebalance::rebalance_walk::RebalanceWalk;
use crate::pool_rebalance::rebalance_attempt::RebalanceAttempt;

// RebalanceEntryMove moves the versions of one listed object, and remembers what it may retire from the source.
pub struct RebalanceEntryMove<'a> {
    pub(super) walk: &'a RebalanceWalk,
    pub(super) set: &'a ErasureObjects,
    // The key's history in all pools, read once for its versions.
    pub(super) history: tokio::sync::Mutex<MigrationHistory>,
    pub(super) candidates: Vec<FileInfo>,
    pub(super) expired: Vec<MigrationExpiredVersion>,
}

impl RebalanceEntryMove<'_> {
pub(super) async fn move_versions(&mut self, versions: &[FileInfo]) {
        for version in versions {
            let stop_fn = RebalanceMetrics {}.log(&self.walk.pools.deps, REBALANCE_METRIC_REBALANCE_OBJECT, self.walk.pool_idx, &[self.walk.bucket.clone(), version.name.clone(), version.version_id.clone()]);
            if !self.move_version(version, &stop_fn).await {
                break; // break out on first error
            }
        }
    }

// Returns false when the walk of the object stops at this version.
    async fn move_version(&mut self, version: &FileInfo, stop_fn: &StopFn) -> bool {
        // Skip transitioned objects for now. TBD
        if version.is_remote() {
            stop_fn(version.size, Some(&anyhow!("ILM Tiered version will be skipped for now")));
            return true;
        }

        // Apply lifecycle rules on the objects that are expired.
        let action = self.walk.lifecycle_action(version, &self.history).await;
        if action.delete() {
            self.skip_expired(version, action, stop_fn);
            return true;
        }
        if version.deleted {
            self.copy_delete_marker(version, stop_fn).await;
            return true;
        }
        self.move_data(version, stop_fn).await
    }

fn skip_expired(&mut self, version: &FileInfo, action: lifecycle::Action, stop_fn: &StopFn) {
        // the walk hands over the deletes of one version and of all versions only (a restored copy is left by it)
        self.candidates.push(version.clone());
        self.expired.push(MigrationExpiredVersion {
            version: version.clone(),
            event: lifecycle::Event { action, ..Default::default() },
            lifecycle_updated_at: self.walk.policy.lifecycle_updated_at,
            source: LC_EVENT_SRC_REBAL,
        });
        stop_fn(version.size, Some(&anyhow!("ILM expired object/version will be skipped")));
    }

// Preserve every marker: older versions may live in another pool.
    async fn copy_delete_marker(&mut self, version: &FileInfo, stop_fn: &StopFn) {
        let (pools, ctx, bucket) = (&self.walk.pools, &self.walk.ctx, self.walk.bucket.as_str());
        let version_id = migration_version_key(&version.version_id);
        let deleted = ErasureServerPools::delete_object(pools, ctx, bucket, &version.name, ObjectOptions {
            versioned: true,
            version_id: version_id.clone(),
            m_time: version.mod_time,
            delete_replication: version.replication_state.clone(),
            src_pool_idx: self.walk.pool_idx as i32,
            data_movement: true,
            delete_marker: true, // make sure we create a delete marker
            skip_rebalancing: true, // make sure we skip the decommissioned pool
            no_audit_log: true,
            ..Default::default()
        }).await;
        let err = deleted.err().filter(|err| !is_data_movement_superseded(err));
        // This can happen when rebalance stop races with ongoing rebalance workers.
        // These rebalance failures can be ignored.
        if err.as_ref().is_some_and(is_gone_or_overwritten) {
            stop_fn(0, None);
            return;
        }
        stop_fn(version.size, err.as_ref());
        rebalance_log_if(ctx, err.as_ref(), &[]);
        if err.is_none() {
            pools.update_pool_stats(self.walk.pool_idx, bucket, version);
            self.candidates.push(version.clone());
        }
        audit_log_rebalance(pools.deps.host, ctx, MovementAudit { api_name: "Rebalance:DeleteMarker", bucket, object: &version.name, version_id: &version_id }, err.as_ref()).await;
    }

// Moves the data of the version, up to three times. Returns false when it failed.
    async fn move_data(&mut self, version: &FileInfo, stop_fn: &StopFn) -> bool {
        let mut attempt = RebalanceAttempt::Failed;
        for _ in 0..3 {
            attempt = self.attempt(version, stop_fn).await;
            if !matches!(attempt, RebalanceAttempt::Failed) {
                break;
            }
        }
        match attempt {
            RebalanceAttempt::Ignored => true,
            RebalanceAttempt::Moved => {
                self.walk.pools.update_pool_stats(self.walk.pool_idx, &self.walk.bucket, version);
                self.candidates.push(version.clone());
                true
            }
            RebalanceAttempt::Failed => false,
        }
    }

async fn attempt(&self, version: &FileInfo, stop_fn: &StopFn) -> RebalanceAttempt {
        let walk = self.walk;
        let mut reader = match self.open(version).await {
            Ok(reader) => reader,
            Err(err) => return self.open_failed(err, stop_fn),
        };
        match walk.pools.rebalance_object(&walk.ctx, walk.pool_idx, &walk.bucket, &mut reader).await {
            Err(err) if !is_data_movement_superseded(&err) => self.copy_failed(version, err, stop_fn),
            _ => {
                stop_fn(version.size, None);
                RebalanceAttempt::Moved
            }
        }
    }

// GetObjectReader.Close is called by rebalanceObject
    async fn open(&self, version: &FileInfo) -> Result<GetObjectReader> {
        let options = ObjectOptions {
            version_id: migration_version_key(&version.version_id),
            no_decryption: true,
            no_lock: true,
            no_audit_log: true,
            ..Default::default()
        };
        self.set.get_object_n_info(ObjectRef::new(&self.walk.bucket, &encode_dir_object(&version.name)), None, &::http::HeaderMap::new(), options).await
    }

fn open_failed(&self, err: Error, stop_fn: &StopFn) -> RebalanceAttempt {
        if is_err_object_not_found(&err) || is_err_version_not_found(&err) {
            // object deleted by the application, nothing to do here we move on.
            stop_fn(0, None);
            return RebalanceAttempt::Ignored;
        }
        rebalance_log_if(&self.walk.ctx, Some(&err), &[]);
        stop_fn(0, Some(&err));
        RebalanceAttempt::Failed
    }

fn copy_failed(&self, version: &FileInfo, err: Error, stop_fn: &StopFn) -> RebalanceAttempt {
        // This can happen when rebalance stop races with ongoing rebalance workers.
        // These rebalance failures can be ignored.
        if is_gone_or_overwritten(&err) {
            stop_fn(0, None);
            return RebalanceAttempt::Ignored;
        }
        rebalance_log_if(&self.walk.ctx, Some(&err), &[]);
        stop_fn(version.size, Some(&err));
        RebalanceAttempt::Failed
    }
}
