use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool_consistency::error_object::{merged_pool_object_info, shares_tier_object};

// ReconciledDelete removes one logical version from every pool that holds a copy of it, under the pools-layer lock.
pub(super) struct ReconciledDelete<'a> {
    pub(super) pools: &'a ErasureServerPools,
    pub(super) ctx: &'a Ctx,
    pub(super) object: ObjectRef<'a>,
    pub(super) options: ObjectOptions,
    pub(super) copies: Vec<PoolObjInfo>,
}

impl ReconciledDelete<'_> {
pub(super) async fn run(mut self) -> Result<ObjectInfo> {
        if let Some(check_precondition) = &self.options.check_precond_fn
            && (check_precondition)(self.copies[0].obj_info.clone()).await
        {
            return Err(Error::new(PreConditionFailed {}));
        }
        self.options.check_precond_fn = None;
        self.options.no_lock = true;
        if self.options.eval_retention_bypass_fn.is_some() || self.options.eval_metadata_fn.is_some() {
            self.evaluate_callbacks().await?;
        }
        if self.options.is_version_purge() {
            self.verify_pools_without_copy().await?;
        }
        if self.options.version_id.is_empty() && (self.options.versioned || self.options.version_suspended) {
            // A single new delete marker hides the current version. Older versions
            // remain history and must not be removed by an unqualified DELETE.
            return self.delete_from_primary().await;
        }
        self.retire_other_copies().await?;
        self.delete_from_primary().await
    }

// A missing pool may have only read-quorum absence. Verify every pool
    // omitted by lookup before mutating the known copies.
    async fn verify_pools_without_copy(&self) -> Result<()> {
        for (index, pool) in self.pools.server_pools.iter().enumerate() {
            if !self.copies.iter().any(|copy| copy.index == index) {
                pool.get_hashed_set(self.object.object).check_purge_absent(self.ctx, self.object.bucket, self.object.object, &self.options.version_id).await?;
            }
        }
        Ok(())
    }

async fn delete_from_primary(&self) -> Result<ObjectInfo> {
        let primary = &self.copies[0];
        let result = self.pools.server_pools[primary.index].delete_object(self.ctx, self.object.bucket, self.object.object, self.options.clone()).await;
        // TODO(port): Go sets Name/replicationDecision even when err != nil
        result.map(|mut object_info| {
            object_info.name = decode_dir_object(self.object.object);
            object_info.replication_decision = self.options.delete_replication.replicate_decision_str.clone();
            object_info
        })
    }

// Retire non-authoritative copies first. If cleanup fails, retain the
    // authoritative version and report the error instead of acknowledging a
    // deletion that would expose an older copy.
    async fn retire_other_copies(&self) -> Result<()> {
        for (position, candidate) in self.copies.iter().enumerate().skip(1) {
            let mut delete_options = self.options.clone();
            delete_options.skip_free_version = shares_tier_object(&candidate.obj_info, &self.copies[..1]) || shares_tier_object(&candidate.obj_info, &self.copies[position + 1..]);
            let result = self.pools.server_pools[candidate.index].delete_object(self.ctx, self.object.bucket, self.object.object, delete_options).await;
            if let Err(err) = result
                && !is_err_object_not_found(&err) && !is_err_version_not_found(&err)
            {
                return Err(err);
            }
        }
        Ok(())
    }

fn is_unqualified_unversioned(&self) -> bool {
        !self.options.versioned && !self.options.delete_marker && self.options.version_id.is_empty()
    }

// The version the callbacks judge, and the failure of looking it up that they are handed with it.
    async fn logical_version(&self) -> Result<(ObjectInfo, Option<Error>)> {
        let (bucket, object) = (self.object.bucket, self.object.object);
        let primary = &self.copies[0].obj_info;
        if primary.delete_marker {
            // Markers can be deleted by version ID. Match the set layer's
            // callback inputs instead of rejecting them as metadata updates.
            let failure = if self.options.version_id.is_empty() || self.options.delete_marker { anyhow::Error::new(StorageError::FileNotFound) } else { anyhow::Error::new(RequestError::MethodNotAllowed) };
            return Ok((primary.clone(), Some(to_object_err(failure, &[bucket, object]))));
        }
        if !self.options.version_id.is_empty() {
            // An addressed version already resolved every copy above.
            return Ok((merged_pool_object_info(&self.copies), None));
        }
        if !self.options.versioned && !self.options.delete_marker {
            return self.null_version().await;
        }
        let versions = self.pools.metadata_pool_infos(self.ctx, bucket, object, self.options.clone()).await?;
        Ok((merged_pool_object_info(&versions), None))
    }

// An unqualified delete when versioning is not active for this key
    // removes or replaces the null version in every pool that holds one,
    // even if a newer non-null version is current for reads.
    async fn null_version(&self) -> Result<(ObjectInfo, Option<Error>)> {
        let (bucket, object) = (self.object.bucket, self.object.object);
        let not_found = || to_object_err(anyhow::Error::new(StorageError::FileNotFound), &[bucket, object]);
        let mut null_options = self.options.clone();
        null_options.version_id = NULL_VERSION_ID.to_string();
        match self.pools.object_pool_infos(self.ctx, bucket, object, null_options).await {
            Ok(null_copies) if null_copies[0].obj_info.delete_marker => Ok((null_copies[0].obj_info.clone(), Some(not_found()))),
            Ok(null_copies) => Ok((merged_pool_object_info(&null_copies), None)),
            // The lookup names the null version, so what it does not find is that version.
            Err(err) if is_err_version_not_found(&err) => Ok((self.copies[0].obj_info.clone(), Some(not_found()))),
            Err(err) => Err(err),
        }
    }

// Keep the retention gate first. These callbacks independently evaluate
    // the logical version and run once before any deletion; the handler only
    // sweeps metadata's transition state after a successful delete.
    // Both callbacks may be handed the same failure.
    async fn evaluate_callbacks(&mut self) -> Result<()> {
        let (logical, failure) = self.logical_version().await?;
        let failure = failure.map(s3lite_errkit::Shared::new);
        self.run_retention_gate(&logical, failure.as_ref()).await?;
        self.run_metadata_callback(logical, failure.as_ref()).await
    }

async fn run_retention_gate(&mut self, logical: &ObjectInfo, failure: Option<&s3lite_errkit::Shared>) -> Result<()> {
        match self.options.eval_retention_bypass_fn.clone() {
            Some(bypass) => {
                (bypass)(logical.clone(), failure.map(s3lite_errkit::Shared::error)).await?;
                self.options.eval_retention_bypass_fn = None;
                if self.is_unqualified_unversioned() {
                    self.options.refuse_locked_overwrite = false;
                }
            }
            None if self.options.refuse_locked_overwrite && self.is_unqualified_unversioned() => {
                refuse_locked_marker_overwrite(self.ctx, self.object, NULL_VERSION_ID, logical, failure)?;
                self.options.refuse_locked_overwrite = false;
            }
            None => {}
        }
        Ok(())
    }

async fn run_metadata_callback(&mut self, logical: ObjectInfo, failure: Option<&s3lite_errkit::Shared>) -> Result<()> {
        let Some(callback) = self.options.eval_metadata_fn.clone() else {
            return Ok(());
        };
        let (_, decision, err) = (callback)(logical, failure.map(s3lite_errkit::Shared::error)).await;
        if let Some(err) = err {
            return Err(err);
        }
        if decision.replicate_any() {
            let version_id = self.options.version_id.clone();
            self.options.set_delete_replication_state(decision, &version_id);
        }
        self.options.eval_metadata_fn = None;
        Ok(())
    }
}
