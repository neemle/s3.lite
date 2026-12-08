use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::admin_types;
use crate::erasure_server_pool_consistency::error_object::{absent_object_error, context_error, is_expired_version, replica_copies_info};
use crate::erasure_server_pool_consistency::data_movement_check::DataMovementCheck;
use crate::erasure_server_pool_consistency::read_snapshot::ReadSnapshot;
use crate::erasure_server_pool_consistency::migration_expired_version::MigrationExpiredVersion;
use crate::erasure_server_pool_consistency::migration_expiry::MigrationExpiry;
use crate::erasure_server_pool_consistency::heal_target::HealTarget;

impl ErasureServerPools {
// objectPoolInfos reads the addressed version in every pool, including pools
    // draining their contents. The caller must hold the pools-layer object lock.
    // An unreadable pool may contain a newer version or metadata; it is not absence.
    pub async fn object_pool_infos(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<Vec<PoolObjInfo>> {
        let mut options = options;
        options.no_lock = true;
        options.check_precond_fn = None;
        let mut copies: Vec<PoolObjInfo> = Vec::new();
        for (index, pool) in self.server_pools.iter().enumerate() {
            // The reference's GetObjectInfo returns the ObjectInfo of a delete marker together with
            // the error
            let (object_info, err) = match pool.get_object_info(ctx, bucket, object, options.clone()).await {
                Ok(object_info) => (object_info, None),
                Err(err) => (object_info_of_err(&err).unwrap_or_default(), Some(err)),
            };
            match err {
                None => copies.push(PoolObjInfo { index, obj_info: object_info, ..Default::default() }),
                // The errors that carry an object are the ones a delete marker is read with: not found for the latest
                // version and method not allowed for an addressed one.
                Some(_) if object_info.delete_marker => {
                    copies.push(PoolObjInfo { index, obj_info: object_info, ..Default::default() });
                }
                Some(err) if !is_err_object_not_found(&err) && !is_err_version_not_found(&err) => return Err(err),
                Some(_) => {}
            }
        }
        copies.sort_by(|left, right| right.obj_info.mod_time.cmp(&left.obj_info.mod_time).then(left.index.cmp(&right.index)));
        if copies.is_empty() {
            return Err(absent_object_error(bucket, object, &options.version_id));
        }
        Ok(copies)
    }

// checkCurrentPreconditions evaluates the public write conditions in
    // opts.CheckPrecondFn against the logical current object across pools,
    // including draining pools. The pool that receives a write may be empty or
    // hold a stale copy, so its local state cannot decide the condition. A
    // current delete marker reads as an absent key: If-Match then fails with
    // ObjectNotFound and If-None-Match may proceed. An unreadable pool may hold
    // the newest object; it is not absence, and its error is returned without
    // evaluating the condition. The caller must hold the pools-layer object lock
    // and, once the condition is accepted, clear the callback so the destination
    // does not evaluate it again against its local copy.
    pub async fn check_current_preconditions(&self, ctx: &Ctx, bucket: &str, object: &str, options: &ObjectOptions) -> Result<()> {
        let lookup = self.object_pool_infos(ctx, bucket, object, ObjectOptions {
            version_id: "".to_string(), // Compare the current object, not the write's version.
            versioned: options.versioned,
            version_suspended: options.version_suspended,
            no_audit_log: true,
            ..Default::default()
        }).await;
        let (copies, mut err) = match lookup {
            Ok(copies) => (copies, None),
            Err(err) => (Vec::new(), Some(err)),
        };
        if err.is_none() && copies[0].obj_info.delete_marker {
            err = Some(to_object_err(anyhow::Error::new(StorageError::FileNotFound), &[bucket, &decode_dir_object(object)]));
        }
        match err {
            None => {
                if (options.check_precond_fn.as_ref().unwrap())(copies[0].obj_info.clone()).await {
                    return Err(Error::new(PreConditionFailed {}));
                }
                Ok(())
            }
            // The lookup names no version, so what it does not find is the name, and a pool that lacks a version of it is
            // not an error at all (object_pool_infos leaves such a pool out).
            Some(err) if !is_err_object_not_found(&err) => Err(err),
            Some(err) if options.has_if_match => Err(err),
            Some(_) => Ok(()),
        }
    }

// checkDataMovementCopies rejects moving a version when another pool holds a
    // newer copy of it, which reads return instead. A cross-pool overwrite can
    // leave such a copy, and a client write can add one while the move copies.
    // Equal timestamps normally identify an interrupted move. Conflicting ties
    // retain the same pool-order winner as reads. While the caller holds the
    // pools-layer object lock, the returned resolver serves the set layer's
    // reconciliation of this version from the same reads. Without opts.NoLock
    // it takes the read lock itself.
    pub async fn check_data_movement_copies(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<GetObjectInfoFn> {
        if options.m_time.is_zero() {
            // The set layer would stamp the moved copy as the newest one.
            return Err(anyhow::Error::from(RequestError::InvalidArgument));
        }
        if options.no_lock {
            return self.data_movement_resolver(ctx, ObjectRef::new(bucket, object), &options).await;
        }
        let lk = self.new_ns_lock(bucket, object);
        let lkctx = lk.get_r_lock(ctx, &self.deps.operation_timeout).await?;
        let res = self.data_movement_resolver(&lkctx.context(), ObjectRef::new(bucket, object), &options).await;
        lk.r_unlock(lkctx);
        res
    }

pub(super) async fn data_movement_resolver(&self, ctx: &Ctx, object: ObjectRef<'_>, options: &ObjectOptions) -> Result<GetObjectInfoFn> {
        let version_id = migration_version_key(&options.version_id);
        let (copies, err) = match self.copies_of_version(ctx, object, &version_id).await {
            Ok(Some(copies)) => (copies, None),
            Ok(None) => (Vec::new(), Some(absent_object_error(object.bucket, object.object, &version_id))),
            Err(err) => return Err(err),
        };
        DataMovementCheck { object, version_id: &version_id, options }.verify(&copies)?;
        let snapshot = ReadSnapshot {
            bucket: object.bucket.to_string(),
            object: object.object.to_string(),
            version_id,
            copies,
            err: err.map(s3lite_errkit::Shared::new),
        };
        Ok(snapshot.into_resolver(self.arc()))
    }
}

impl ErasureServerPools {
// copiesOfVersion reads the addressed version in every pool; None when no pool holds it.
    pub async fn copies_of_version(&self, ctx: &Ctx, object: ObjectRef<'_>, version_id: &str) -> Result<Option<Vec<PoolObjInfo>>> {
        let options = ObjectOptions { version_id: version_id.to_string(), no_audit_log: true, ..Default::default() };
        match self.object_pool_infos(ctx, object.bucket, object.object, options).await {
            Ok(copies) => Ok(Some(copies)),
            Err(err) if is_err_object_not_found(&err) || is_err_version_not_found(&err) => Ok(None),
            Err(err) => Err(err),
        }
    }

// applyMigrationExpiry runs the logical expiry path before migration retires
    // any remaining source copies. This keeps replication and tier cleanup under
    // their normal ownership and makes lifecycle configuration changes fail safe.
    pub async fn apply_migration_expiry(&self, ctx: &Ctx, object: ObjectRef<'_>, source: usize, expired: &[MigrationExpiredVersion]) -> Result<()> {
        if expired.is_empty() {
            return Ok(());
        }
        let Ok((lifecycle_config, lifecycle_updated_at)) = self.deps.buckets.bucket_metadata_sys.get_lifecycle_config(object.bucket).await else {
            return Err(Error::new(PreConditionFailed {}));
        };
        if expired.iter().any(|pending| pending.lifecycle_updated_at != lifecycle_updated_at) {
            return Err(Error::new(PreConditionFailed {}));
        }
        let expiry = MigrationExpiry {
            pools: self,
            ctx,
            object,
            encoded_object: encode_dir_object(object.object),
            source,
            event_source: expired.iter().map(|pending| pending.source).find(|event_source| *event_source != LC_EVENT_SRC_NONE).unwrap_or(LC_EVENT_SRC_DECOM),
            lifecycle_config,
            retention: self.deps.buckets.bucket_object_lock_sys.get_value(object.bucket).await?,
            replication_config: get_replication_config(self.deps.buckets, ctx, object.bucket).await?,
        };
        expiry.apply_all(expired).await
    }

// removeMovedVersions retires only the source versions in the walker's
    // snapshot. A concurrent delete can create a new marker in the source pool; deleting the whole prefix would
    // remove that marker and expose moved data. Versions in expired were not moved because ILM deletes them.
    // They must stay in the source until the ordinary expiry path has deleted them: that path owns replication
    // state and tier cleanup, and it re-evaluates the current lifecycle rule. A migration cleanup must never
    // turn an asynchronous ILM decision into an unconditional physical purge. It returns how many source
    // versions were removed, including versions deleted by ILM before cleanup. (the reference returns (int,
    // error) and the count is meaningful with an error too; Result<usize> drops it on error.)
    pub async fn remove_moved_versions(&self, ctx: &Ctx, moved: MovedVersions<'_>, expired: &[MigrationExpiredVersion]) -> Result<usize> {
        let error = self.retire_moved_versions(ctx, moved, expired).await.err();
        let removed = self.count_absent_migration_versions(ctx, moved).await;
        if let Some(cerr) = context_error(ctx) {
            return Err(cerr);
        }
        if let Some(error) = error {
            return Err(error);
        }
        removed
    }

// retireMovedVersions does not infer physical progress from a pool-level read
    // or delete result. Decommission verifies the entire walk snapshot once after
    // this cleanup and tier GC, including versions concurrently deleted by clients.
    pub async fn retire_moved_versions(&self, ctx: &Ctx, moved: MovedVersions<'_>, expired: &[MigrationExpiredVersion]) -> Result<()> {
        if let Some(err) = context_error(ctx) {
            return Err(err);
        }
        self.apply_migration_expiry(ctx, moved.object, moved.source, expired).await?;
        if moved.versions.is_empty() {
            return Ok(());
        }
        let object = encode_dir_object(moved.object.object);
        let lk = self.new_ns_lock(moved.object.bucket, &object);
        let lkctx = lk.get_lock(ctx, &self.deps.operation_timeout).await?;
        let locked_ctx = lkctx.context();
        let encoded = MovedVersions { object: ObjectRef::new(moved.object.bucket, &object), ..moved };
        let res = self.retire_versions_locked(&locked_ctx, encoded, expired).await;
        lk.unlock_exclusive(lkctx);
        res
    }

// The caller holds the writer lock of the (encoded) object.
    pub(super) async fn retire_versions_locked(&self, ctx: &Ctx, moved: MovedVersions<'_>, expired: &[MigrationExpiredVersion]) -> Result<()> {
        for version in moved.versions {
            self.retire_version(ctx, moved, expired, version).await?;
        }
        Ok(())
    }

pub(super) async fn retire_version(&self, ctx: &Ctx, moved: MovedVersions<'_>, expired: &[MigrationExpiredVersion], version: &FileInfo) -> Result<()> {
        let version_id = migration_version_key(&version.version_id);
        let Some(copies) = self.copies_of_version(ctx, moved.object, &version_id).await? else {
            return Ok(());
        };
        let Some(source_copy) = copies.iter().find(|copy| copy.index == moved.source) else {
            return Ok(());
        };
        let source_info = &source_copy.obj_info;
        if source_info.mod_time != version.mod_time || source_info.delete_marker != version.deleted {
            return Err(Error::new(PreConditionFailed {}));
        }
        if is_expired_version(expired, version) {
            // The logical expiry path owns this version. Keeping the source is
            // also the retry point if that path failed or the pool check races it.
            return Ok(());
        }
        // Successful movement is not enough if the destination changed again.
        // Keep the source unless another copy still preserves its read result.
        let retained = copies.iter().find(|copy| copy.index != moved.source);
        if retained.is_none_or(|copy| copy.obj_info.mod_time < source_info.mod_time) {
            return Err(Error::new(PreConditionFailed {}));
        }
        self.delete_source_version(ctx, moved, version_id).await
    }

// Deletes the version from the source pool; a version that is gone already is deleted.
    pub(super) async fn delete_source_version(&self, ctx: &Ctx, moved: MovedVersions<'_>, version_id: String) -> Result<()> {
        let options = ObjectOptions {
            version_id,
            no_lock: true,
            no_audit_log: true,
            skip_free_version: true, // preserve the old prefix cleanup's tier-GC behavior
            ..Default::default()
        };
        match self.server_pools[moved.source].delete_object(ctx, moved.object.bucket, moved.object.object, options).await {
            Err(err) if !is_err_object_not_found(&err) && !is_err_version_not_found(&err) => Err(err),
            _ => Ok(()),
        }
    }
}

impl ErasureServerPools {
// Healing also commits object metadata. Both queued healing and drive healing
    // must use the same namespace as pooled writes, rather than racing them under a destination
    // set's independent namespace. Like the reference, the result travels together with the error:
    // a failed heal still reports which bucket/object/version it was about (the admin heal items
    // are built from it).
    pub async fn heal_object_in_pool(&self, ctx: &Ctx, erasure_objects: &ErasureObjects, target: HealTarget<'_>, options: admin_types::HealOpts) -> (admin_types::HealResultItem, Option<Error>) {
        let HealTarget { object: ObjectRef { bucket, object }, version_id } = target;
        let mut options = options;
        if !self.single_pool() && !options.no_lock {
            let lk = self.new_ns_lock(bucket, object);
            let lkctx = match lk.get_lock(ctx, &self.deps.operation_timeout).await {
                Ok(lkctx) => lkctx,
                Err(err) => return (admin_types::HealResultItem::default(), Some(err)),
            };
            let ctx = lkctx.context();
            options.no_lock = true;
            let result = erasure_objects.heal_object(&ctx, target.object, version_id, options).await;
            lk.unlock_exclusive(lkctx);
            return result;
        }
        erasure_objects.heal_object(ctx, target.object, version_id, options).await
    }
}

impl ErasureServerPools {
pub async fn replica_object_info(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        let mut options = options;
        if options.version_id.is_empty() {
            options.version_id = NULL_VERSION_ID.to_string();
        }
        let version_id = options.version_id.clone();
        let (copies, error) = match self.object_pool_infos(ctx, bucket, object, options).await {
            Ok(copies) => (copies, None),
            Err(err) => (Vec::new(), Some(err)),
        };
        replica_copies_info(&copies, error, bucket, object, &version_id)
    }
}
