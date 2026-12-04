use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::internal::bucket::lifecycle;
use crate::erasure_server_pool::erasure_server_pools::ErasureServerPools;
use crate::erasure_server_pool::delete_marker::{delete_quorum_missing, pool_readable};
use crate::erasure_server_pool::pool_errs::PoolErrs;
use crate::erasure_server_pool_consistency::absent_object_error;

// PoolsDelete deletes one object under the lock that the caller holds, from the pool or the pools that hold it.
pub(super) struct PoolsDelete<'a> {
    pub(super) pools: &'a ErasureServerPools,
    pub(super) ctx: &'a Ctx,
    // The object as the pools store it, with its directory encoding.
    pub(super) object: ObjectRef<'a>,
    pub(super) options: ObjectOptions,
}

impl PoolsDelete<'_> {
// The deleted object, named as the caller names it.
    fn named(&self, mut object_info: ObjectInfo) -> ObjectInfo {
        object_info.name = decode_dir_object(self.object.object);
        object_info
    }

pub(super) async fn run(mut self) -> Result<ObjectInfo> {
        let ObjectRef { bucket, object } = self.object;

        // A purge of all versions approves and deletes on the history it reads
        // itself. The checks below decide by other options and would discard it.
        if self.options.delete_all_versions {
            return self.pools.engine().delete_all_versions(self.ctx, bucket, object, self.options).await;
        }

        self.refuse_locked_marker_replacement().await?;
        self.approve_expiry().await?;

        if self.options.delete_prefix {
            self.pools.delete_prefix(self.ctx, bucket, object).await;
            return Ok(ObjectInfo::default());
        }

        if self.options.data_movement {
            return self.delete_for_data_movement().await;
        }

        if self.is_reconciled() {
            return self.pools.delete_object_reconciled(self.ctx, bucket, object, self.options).await;
        }
        self.delete_where_found().await
    }

// A delete marker that names a version replaces that version in
    // whichever pool holds it.
    async fn refuse_locked_marker_replacement(&self) -> Result<()> {
        let options = &self.options;
        if !(options.refuse_locked_overwrite && options.delete_marker && !options.version_id.is_empty() && !self.pools.single_pool()) {
            return Ok(());
        }
        let (bucket, object) = (self.object.bucket, self.object.object);
        let lookup = ObjectOptions { version_id: options.version_id.clone(), no_lock: true, no_audit_log: true, ..Default::default() };
        let (found, failure) = match self.pools.replica_object_info(self.ctx, bucket, object, lookup).await {
            Ok(found) => (found, None),
            Err(err) => (ObjectInfo::default(), Some(s3lite_errkit::Shared::new(err))),
        };
        refuse_locked_marker_overwrite(self.ctx, self.object, &options.version_id, &found, failure.as_ref())
    }

// An ILM expiry is decided on the versions in one pool. Under the lock,
    // check it with the versions in all pools; the sets then take it as
    // decided, without a recheck by the versions each one holds. They only
    // keep a version whose protection they read differently.
    async fn approve_expiry(&mut self) -> Result<()> {
        if !self.pools.expiry_needs_all_pools(&self.options) {
            return Ok(());
        }
        // TODO(port): Go returns ObjectInfo{Name: decodeDirObject(object), VersionID: opts.VersionID} with the error
        let approved = self.pools.check_expiry_all_pools(self.ctx, self.object.bucket, self.object.object, &self.options).await?;
        self.options.expiration.checked_all_pools = true;
        self.options.expiration.approved_protection = approved;
        Ok(())
    }

async fn delete_for_data_movement(mut self) -> Result<ObjectInfo> {
        let ObjectRef { bucket, object } = self.object;
        self.options.no_lock = true;
        self.pools.check_data_movement_copies(self.ctx, bucket, object, self.options.clone()).await?;
        // A marker still needs a destination when it is the only version of
        // this key outside the draining pool.
        let index = self.pools.get_pool_idx_no_lock(self.ctx, bucket, object, 0).await?;
        if index == self.options.src_pool_idx {
            return Err(DataMovementOverwriteErr { bucket: bucket.to_string(), object: object.to_string(), version_id: self.options.version_id.clone(), err: Some(anyhow::Error::new(RebalanceError::SrcDstPoolSame).into()) }.into());
        }
        let deleted = self.pools.server_pools[index as usize].delete_object(self.ctx, bucket, object, self.options.clone()).await;
        deleted.map(|object_info| self.named(object_info))
    }

// Resolve a physical purge by its addressed version even on a replica
    // receiver: latest-key routing can select a different pool or miss copies.
    // An ILM version expiry that the pools approved above, under this lock and
    // with the versions in all pools, removes every copy of the version too:
    // a copy left in another pool would stay readable, and a tiered one would
    // outlive the remote object its expiry deletes next. Marker creation,
    // restored-copy expiry and specialized movement/scanner operations retain
    // their existing routing.
    fn is_reconciled(&self) -> bool {
        let options = &self.options;
        let approved_expiry = options.expiration.expire && options.expiration.checked_all_pools && !options.transition.expire_restored;
        // A data movement was answered before this is asked (run), so no option of it is judged here.
        let reconcile_version = !options.version_id.is_empty() &&
            (!options.replication_request || options.is_version_purge()) && (!options.expiration.expire || approved_expiry) && !options.incl_free_versions;
        let reconcile_unaddressed_lock = options.version_id.is_empty() && !options.versioned && !options.delete_marker &&
            options.refuse_locked_overwrite && !options.replication_request && !options.expiration.expire && !options.incl_free_versions;
        !self.pools.single_pool() && (options.check_precond_fn.is_some() || reconcile_version || reconcile_unaddressed_lock)
    }

// Deletes where the lookup finds the object.
    async fn delete_where_found(mut self) -> Result<ObjectInfo> {
        let (bucket, object) = (self.object.bucket, self.object.object);
        let (found, readable_pools) = self.look_up().await?;

        // Evaluate the conditional (If-Match) precondition while the write lock
        // acquired above is held, before the delete-marker short-circuit and before
        // any version is removed. The object's writers take the same lock (see the
        // note at the lock above), so the object cannot change between the check
        // and the delete. Multi-pool conditional deletes return above, through
        // deleteObjectReconciled, under the same pools lock.
        self.check_precondition(&found).await?;

        // Delete marker already present we are not going to create new delete markers.
        if found.obj_info.delete_marker && self.options.version_id.is_empty() {
            return Ok(self.named(found.obj_info));
        }

        // Retire older copies before the newest copy for unversioned objects.
        if !readable_pools.is_empty() && !self.options.versioned && !self.options.version_suspended {
            if found.obj_info.transitioned_object.status == lifecycle::TRANSITION_COMPLETE {
                // Restored and remote copies can share a tier object. Reuse the
                // reconciliation which keeps that reference out of premature GC.
                return self.pools.delete_object_reconciled(self.ctx, bucket, object, self.options).await;
            }
            return self.pools.delete_object_from_all_pools(self.ctx, self.object, self.options, &readable_pools).await;
        }

        // All replication requests needs to go to pool with the object.
        if self.options.replication_request {
            let deleted = self.pools.server_pools[found.index].delete_object(self.ctx, bucket, object, self.options.clone()).await;
            return deleted.map(|object_info| self.named(object_info));
        }

        // A delete marker hides the object in every pool. When more than one pool
        // holds the object, put the marker into the first one with a readable
        // version whose set can take the write, so that a set without quorum does
        // not fail the delete while another pool could take the marker.
        if self.options.version_id.is_empty() && readable_pools.len() > 1 {
            let writable = self.pools.server_pools.iter().enumerate().find(|(index, pool)| pool_readable(&readable_pools, *index) && !delete_quorum_missing(pool, object));
            if let Some((_, pool)) = writable {
                return pool.delete_object(self.ctx, bucket, object, self.options.clone()).await.map(|object_info| self.named(object_info));
            }
        }

        self.delete_in_each_pool().await
    }

// The pool that holds the latest version, and the pools that hold a readable version.
    async fn look_up(&self) -> Result<(PoolObjInfo, Vec<PoolErrs>)> {
        let (bucket, object) = (self.object.bucket, self.object.object);
        let mut lookup_options = self.options.clone();
        lookup_options.no_lock = true;
        let (found, readable_pools, err) = self.pools.get_pool_info_existing_with_opts(self.ctx, bucket, object, lookup_options).await;
        match err {
            Some(err) => Err(self.look_up_failure(err).await),
            None => Ok((found, readable_pools)),
        }
    }

async fn look_up_failure(&self, err: Error) -> Error {
        let (bucket, object) = (self.object.bucket, self.object.object);
        let options = &self.options;
        if s3lite_errkit::find::<_, InsufficientReadQuorum>(&err).is_some() {
            return InsufficientWriteQuorum::default().into();
        }
        // Lookup can return before the set's purge confirmation. Check here,
        // before any callback can change the request into a metadata update.
        // The lookup never answers a missing version: it reads the latest one, and a pool that holds no version of the name
        // answers the missing name.
        if options.is_version_purge() && is_err_object_not_found(&err) {
            if let Err(absent) = self.pools.check_purge_absent(self.ctx, bucket, object, &options.version_id).await {
                return absent;
            }
        }
        // A conditional (If-Match) delete addressing a specific version treats an
        // absent key as an absent version. getPoolInfoExistingWithOpts strips
        // VersionID, so a missing key surfaces ObjectNotFound here even for a
        // version-scoped delete; normalize it to VersionNotFound (NoSuchVersion),
        // matching this function's tail. The unconditional path is unchanged.
        if options.check_precond_fn.is_some() && !options.version_id.is_empty() && is_err_object_not_found(&err) {
            return VersionNotFound { bucket: bucket.to_string(), object: object.to_string(), version_id: options.version_id.clone(), ..Default::default() }.into();
        }
        err
    }

// Evaluates the precondition of a conditional delete; lower layers must not evaluate it again.
    async fn check_precondition(&mut self, found: &PoolObjInfo) -> Result<()> {
        let Some(check_precondition) = self.options.check_precond_fn.take() else {
            return Ok(());
        };
        let current = self.conditional_target(found).await?;
        if check_precondition(current).await {
            return Err(PreConditionFailed::default().into());
        }
        Ok(())
    }

// The version that the precondition is evaluated against.
    async fn conditional_target(&self, found: &PoolObjInfo) -> Result<ObjectInfo> {
        let (bucket, object) = (self.object.bucket, self.object.object);
        let options = &self.options;
        // pinfo.ObjInfo is the current latest version. getPoolInfoExistingWithOpts
        // intentionally strips VersionID, so for a version-scoped delete read the
        // specifically addressed version and evaluate the precondition against it.
        if options.version_id.is_empty() {
            if found.obj_info.name.is_empty() {
                // The current state could not be read (e.g. read-quorum loss); refuse
                // the conditional delete rather than act on an unverified precondition.
                return Err(InsufficientReadQuorum::default().into());
            }
            return Ok(found.obj_info.clone());
        }
        let mut version_options = options.clone();
        version_options.no_lock = true; // delete lock already held above
        version_options.check_precond_fn = None;
        let read = self.pools.server_pools[found.index].get_object_info(self.ctx, bucket, object, version_options).await;
        let err = match read {
            Ok(version_info) => return Ok(version_info),
            Err(err) => err,
        };
        let version_info = object_info_of_err(&err).unwrap_or_default(); // Go: vi is returned together with verr
        if is_err_method_not_allowed(&err) {
            // verr is nil for a live version, or MethodNotAllowed with a populated
            // delete-marker ObjectInfo when the addressed version is a delete
            // marker (the only MethodNotAllowed that a version read of a pool returns). In the latter case evaluate the precondition against the
            // marker, which fails any If-Match (-> 412), rather than surfacing 405.
            return Ok(version_info);
        }
        // Genuine read failure for the addressed version: a missing
        // version -> VersionNotFound (NoSuchVersion), read-quorum loss, etc.
        if options.is_version_purge() && (is_err_object_not_found(&err) || is_err_version_not_found(&err)) {
            self.pools.check_purge_absent(self.ctx, bucket, object, &options.version_id).await?;
        }
        Err(err)
    }

async fn delete_in_each_pool(&self) -> Result<ObjectInfo> {
        let (bucket, object) = (self.object.bucket, self.object.object);
        for pool in &self.pools.server_pools {
            match pool.delete_object(self.ctx, bucket, object, self.options.clone()).await {
                Err(err) if !is_err_object_not_found(&err) && !is_err_version_not_found(&err) => {
                    // TODO(port): Go returns objInfo (Name set) together with err
                    return Err(err);
                }
                Ok(deleted) => return Ok(self.named(deleted)),
                Err(_) => {}
            }
        }

        // TODO(port): Go returns objInfo together with the error
        // Every pool answered that it holds nothing of the name or of the version.
        Err(absent_object_error(bucket, object, &self.options.version_id))
    }
}
