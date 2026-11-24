use crate::prelude::*;
use crate::*;
use crate::internal::bucket::lifecycle;
use crate::pool_decommission::pool_walk::PoolWalk;
use crate::pool_decommission::decommission_attempt::DecommissionAttempt;
use crate::pool_decommission::decom_metrics::DecomMetrics;
use crate::pool_decommission::decom_audit::audit_log_decom;
use crate::pool_decommission::movement_audit::MovementAudit;

// DecommissionEntryMove moves the versions of one listed object, and remembers what it may retire from the source.
pub struct DecommissionEntryMove<'a> {
    pub(super) walk: &'a PoolWalk,
    pub(super) set: &'a ErasureObjects,
    // The key's history in all pools, read once for its versions.
    pub(super) history: tokio::sync::Mutex<MigrationHistory>,
    pub(super) candidates: Vec<FileInfo>,
    pub(super) expired: Vec<MigrationExpiredVersion>,
}

impl DecommissionEntryMove<'_> {
pub(super) async fn move_versions(&mut self, versions: &[FileInfo]) {
        for version in versions {
            let stop_fn = DecomMetrics {}.log(&self.walk.pools.deps, DECOM_METRIC_DECOMMISSION_OBJECT, self.walk.index, &[self.walk.bucket.name.clone(), version.name.clone(), version.version_id.clone()]);
            if !self.move_version(version, &stop_fn).await {
                break; // break out on first error
            }
        }
    }

// Returns false when the walk of the object stops at this version.
    async fn move_version(&mut self, version: &FileInfo, stop_fn: &StopFn) -> bool {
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
        // the walk hands over the deletes of one version and of all versions only (a restored copy is dealt with by it)
        if ilm_deletes_version_only(action) || !version.is_remote() {
            self.candidates.push(version.clone());
            // Run the logical expiry before retiring the source.
            // A full-object expiry is safe here only for hot-tier
            // metadata; transitioned objects retain their tier cleanup
            // ownership in the ordinary expiry worker.
            self.expired.push(MigrationExpiredVersion {
                version: version.clone(),
                event: lifecycle::Event { action, ..Default::default() },
                lifecycle_updated_at: self.walk.policy.lifecycle_updated_at,
                source: LC_EVENT_SRC_DECOM,
            });
        }
        stop_fn(version.size, Some(&anyhow!("ILM expired object/version will be skipped")));
    }

// Preserve every marker: older versions may live in another pool.
    async fn copy_delete_marker(&mut self, version: &FileInfo, stop_fn: &StopFn) {
        let (pools, ctx, bucket) = (&self.walk.pools, &self.walk.ctx, self.walk.bucket.name.as_str());
        let version_id = migration_version_key(&version.version_id);
        let deleted = ErasureServerPools::delete_object(pools, ctx, bucket, &version.name, ObjectOptions {
            // Since we are preserving a delete marker, we have to make sure this is always true.
            // regardless of the current configuration of the bucket we must preserve all versions
            // on the pool being decommissioned.
            versioned: true,
            version_id: version_id.clone(),
            m_time: version.mod_time,
            delete_replication: version.replication_state.clone(),
            src_pool_idx: self.walk.index as i32,
            data_movement: true,
            delete_marker: true, // make sure we create a delete marker
            skip_decommissioned: true, // make sure we skip the decommissioned pool
            no_audit_log: true,
            ..Default::default()
        }).await;
        let err = deleted.err().filter(|err| !is_data_movement_superseded(err));
        if err.as_ref().is_some_and(is_gone_or_overwritten) {
            // This can happen when rebalance stop races with ongoing rebalance workers.
            // These rebalance failures can be ignored.
            stop_fn(0, None);
            return;
        }
        stop_fn(version.size, err.as_ref());
        decom_log_if(ctx, err.as_ref(), &[]);
        self.walk.count_item(0, err.is_some()).await;
        if err.is_none() {
            self.candidates.push(version.clone());
        }
        audit_log_decom(pools.deps.host, ctx, MovementAudit { api_name: "DecomCopyDeleteMarker", bucket, object: &version.name, version_id: &version_id }, err.as_ref()).await;
    }

// Moves the data of the version, up to three times. Returns false when it failed.
    async fn move_data(&mut self, version: &FileInfo, stop_fn: &StopFn) -> bool {
        let mut attempt = DecommissionAttempt::Failed { retry: true };
        // gr.Close() is ensured by decommissionObject().
        for _ in 0..3 {
            attempt = if version.is_remote() { self.move_tiered(version, stop_fn).await } else { self.move_hot(version, stop_fn).await };
            if !matches!(attempt, DecommissionAttempt::Failed { retry: true }) {
                break;
            }
        }
        match attempt {
            DecommissionAttempt::Ignored => true,
            DecommissionAttempt::Moved => {
                self.walk.count_item(version.size, false).await;
                self.candidates.push(version.clone());
                true
            }
            DecommissionAttempt::Failed { .. } => {
                self.walk.count_item(version.size, true).await;
                false
            }
        }
    }

async fn move_tiered(&self, version: &FileInfo, stop_fn: &StopFn) -> DecommissionAttempt {
        let walk = self.walk;
        let options = ObjectOptions {
            version_id: migration_version_key(&version.version_id),
            m_time: version.mod_time,
            user_defined: version.metadata.clone(),
            src_pool_idx: walk.index as i32,
            data_movement: true,
            ..Default::default()
        };
        let moved = walk.pools.decom_tiered_object(&walk.ctx, ObjectRef::new(&walk.bucket.name, &version.name), version.clone(), options).await;
        let err = moved.err().filter(|err| !is_data_movement_superseded(err));
        if err.as_ref().is_some_and(is_gone_or_overwritten) {
            stop_fn(0, None);
            return DecommissionAttempt::Ignored;
        }
        stop_fn(version.size, err.as_ref());
        decom_log_if(&walk.ctx, err.as_ref(), &[]);
        if err.is_some() { DecommissionAttempt::Failed { retry: false } } else { DecommissionAttempt::Moved }
    }

async fn move_hot(&self, version: &FileInfo, stop_fn: &StopFn) -> DecommissionAttempt {
        let walk = self.walk;
        let options = ObjectOptions {
            version_id: migration_version_key(&version.version_id),
            no_decryption: true,
            no_lock: true,
            no_audit_log: true,
            ..Default::default()
        };
        let opened = self.set.get_object_n_info(ObjectRef::new(&walk.bucket.name, &encode_dir_object(&version.name)), None, &::http::HeaderMap::new(), options).await;
        let mut reader = match opened {
            Ok(reader) => reader,
            Err(err) if is_err_object_not_found(&err) || is_err_version_not_found(&err) => {
                // object deleted by the application, nothing to do here we move on.
                stop_fn(0, None);
                return DecommissionAttempt::Ignored;
            }
            Err(err) => return self.open_failed(version, err, stop_fn),
        };
        match walk.pools.decommission_object(&walk.ctx, walk.index, &walk.bucket.name, &mut reader).await {
            Err(err) if !is_data_movement_superseded(&err) => self.copy_failed(version, err, stop_fn),
            _ => {
                stop_fn(version.size, None);
                DecommissionAttempt::Moved
            }
        }
    }

fn open_failed(&self, version: &FileInfo, err: Error, stop_fn: &StopFn) -> DecommissionAttempt {
        let walk = self.walk;
        // if usage-cache.bin is not readable log and ignore it.
        if walk.bucket.name == walk.pools.sys().meta() && version.name.contains(DATA_USAGE_CACHE_NAME) {
            stop_fn(version.size, Some(&err));
            decom_log_if(&walk.ctx, Some(&err), &[]);
            return DecommissionAttempt::Ignored;
        }
        decom_log_if(&walk.ctx, Some(&err), &[]);
        stop_fn(version.size, Some(&err));
        DecommissionAttempt::Failed { retry: true }
    }

fn copy_failed(&self, version: &FileInfo, err: Error, stop_fn: &StopFn) -> DecommissionAttempt {
        if is_gone_or_overwritten(&err) {
            stop_fn(0, None);
            return DecommissionAttempt::Ignored;
        }
        stop_fn(version.size, Some(&err));
        decom_log_if(&self.walk.ctx, Some(&err), &[]);
        DecommissionAttempt::Failed { retry: true }
    }
}
