use crate::prelude::*;
use crate::*;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ctx::Ctx;
use futures::future::join_all;
use crate::erasure_server_pool::erasure_server_pools::ErasureServerPools;
use crate::erasure_server_pool::pool_read::PoolRead;

impl ErasureServerPools {
// getLatestObjectInfoWithIdx returns the objectInfo of the latest object from multiple pools (this function
    // is present in-case there were duplicate writes to both pools, this function also returns the additional index
    // where the latest object exists, that is used to start the GetObject stream. NOTE: returns (ObjectInfo, int,
    // error); the error is Option because the other values are used on error.
    pub async fn get_latest_object_info_with_idx(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> (ObjectInfo, i32, Option<Error>) {
        let object = encode_dir_object(object);
        let mut reads = self.read_pools(ctx, bucket, &object, &options).await;

        // Sort the objInfos such that we always serve latest
        // this is a defensive change to handle any duplicate
        // content that may have been created, we always serve
        // the latest object. On tiebreak, select the lowest pool index.
        reads.sort_by(|left, right| right.object_info.mod_time.cmp(&left.object_info.mod_time).then(left.pool_index.cmp(&right.pool_index)));

        for read in reads {
            let Some(err) = read.err else {
                return (read.object_info, read.pool_index, None);
            };
            if !is_err_object_not_found(&err) && !is_err_version_not_found(&err) {
                // some errors such as MethodNotAllowed for delete marker
                // should be returned upwards.
                return (read.object_info, read.pool_index, Some(err));
            }
            // When its a delete marker and versionID is empty
            // we should simply return the error right away.
            if read.object_info.delete_marker && options.version_id.is_empty() {
                return (read.object_info, read.pool_index, Some(err));
            }
        }

        (ObjectInfo::default(), -1, Some(absent_object_error(bucket, &object, &options.version_id)))
    }

pub(super) async fn read_pools(&self, ctx: &Ctx, bucket: &str, object: &str, options: &ObjectOptions) -> Vec<PoolRead> {
        let futs = self.server_pools.iter().enumerate().map(|(index, pool)| {
            let pool = pool.clone();
            let options = options.clone();
            async move {
                let (object_info, err) = match pool.get_object_info(ctx, bucket, object, options).await {
                    Ok(object_info) => (object_info, None),
                    // The reference keeps the ObjectInfo returned alongside the error (delete
                    // markers)
                    Err(err) => (object_info_of_err(&err).unwrap_or_default(), Some(err)),
                };
                PoolRead { pool_index: index as i32, object_info, err }
            }
        });
        join_all(futs).await
    }

pub async fn get_object_info(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        let mut ctx = ctx.clone();
        let mut options = options;
        check_get_obj_args(&ctx, self.sys(), bucket, object)?;

        // This is a special call attempted first to check for SOS-API calls.
        if let Ok(obj_info) = veeam_sosapi_head_object(VeeamHost { buckets: self.deps.buckets, api: self }, &ctx, ObjRef { bucket, object }, options.clone()).await {
            return Ok(obj_info);
        }

        // reset any error to 'nil', and object info to be empty.

        let object = encode_dir_object(object);

        if self.single_pool() {
            return self.server_pools[0].get_object_info(&ctx, bucket, &object, options).await;
        }

        let mut lock: Option<(Arc<dyn RWLocker>, LockContext)> = None;
        if !options.no_lock {
            options.no_lock = true; // avoid taking locks at lower levels for multi-pool setups.

            // Lock the object before reading.
            let lk = self.new_ns_lock(bucket, &[&object]);
            let lkctx = lk.get_r_lock(&ctx, &self.deps.operation_timeout).await?;
            ctx = lkctx.context();
            lock = Some((lk, lkctx)); // defer lk.RUnlock(lkctx)
        }

        let (obj_info, _, error) = self.get_latest_object_info_with_idx(&ctx, bucket, &object, options).await;
        if let Some((lk, lkctx)) = lock {
            lk.r_unlock(lkctx);
        }
        // The reference returns objInfo together with err: the info rides on the error
        match error {
            Some(err) => Err(with_object_info(obj_info, err)),
            None => Ok(obj_info),
        }
    }

// PutObject - writes an object to least used erasure pool.
    pub async fn put_object(&self, ctx: &Ctx, object: ObjectRef<'_>, data: &mut PutObjReader, options: ObjectOptions) -> Result<ObjectInfo> {
        let mut ctx = ctx.clone();
        let mut options = options;
        let ObjectRef { bucket, object } = object;
        // Validate put object input args.
        check_put_object_args(&ctx, self.sys(), bucket, object)?;

        let object = encode_dir_object(object);
        if self.single_pool() {
            let _ = self.get_pool_idx(&ctx, bucket, &object, data.size()).await?;
            return self.server_pools[0].put_object(ObjectRef::new(bucket, &object), data, options).await;
        }

        let mut lock: Option<(Arc<dyn RWLocker>, LockContext)> = None;
        if !options.no_lock {
            let lk = self.new_ns_lock(bucket, &[&object]);
            let lkctx = lk.get_lock(&ctx, &self.deps.operation_timeout).await?;
            ctx = lkctx.context();
            lock = Some((lk, lkctx)); // defer lk.Unlock(lkctx)
        }
        options.no_lock = true;

        let res = self.put_object_locked(&ctx, ObjectRef::new(bucket, &object), data, options).await;
        if let Some((lk, lkctx)) = lock {
            lk.unlock_exclusive(lkctx);
        }
        res
    }

// body of PutObject after the (deferred) object lock was taken
    pub async fn put_object_locked(&self, ctx: &Ctx, object: ObjectRef<'_>, data: &mut PutObjReader, options: ObjectOptions) -> Result<ObjectInfo> {
        let mut options = options;
        self.check_write_conditions(ctx, object, &mut options).await?;

        let index = self.get_write_pool_idx(ctx, object, data.size(), true).await?;

        if options.data_movement && index == options.src_pool_idx {
            return Err(DataMovementOverwriteErr {
                bucket: object.bucket.to_string(),
                object: object.object.to_string(),
                version_id: options.version_id.clone(),
                err: Some(anyhow::Error::new(RebalanceError::SrcDstPoolSame).into()),
            }.into());
        }

        self.set_replica_callbacks(&mut options);
        let stored = self.server_pools[index as usize].put_object(object, data, options.clone()).await?;
        if options.replica_lock_reconcile && !options.data_movement {
            self.retire_replica_copies(ctx, object, index as usize, &stored).await?;
        }
        Ok(stored)
    }

// Checks the public write conditions, and the copies of a version that data movement moves.
    pub(super) async fn check_write_conditions(&self, ctx: &Ctx, object: ObjectRef<'_>, options: &mut ObjectOptions) -> Result<()> {
        // Public write conditions compare the logical current object while the
        // pools-layer write lock is held. The destination selected by capacity may
        // be empty or stale, and draining pools can still hold the current object.
        // Replica callbacks retain their existing addressed-version semantics and
        // metadata reconciliation at the set layer.
        if options.check_precond_fn.is_some() && !options.replication_request &&
            !options.replica_lock_reconcile && !options.data_movement {
            self.check_current_preconditions(ctx, object.bucket, object.object, options).await?;
            // Do not repeat an accepted condition against the destination's copy.
            options.check_precond_fn = None;
        }

        if options.data_movement {
            let resolve = self.check_data_movement_copies(ctx, object.bucket, object.object, options.clone()).await?;
            options.replica_object_info = Some(resolve);
        }
        Ok(())
    }

// The callbacks with which the destination reads the other copies of the object.
    pub(super) fn set_replica_callbacks(&self, options: &mut ObjectOptions) {
        if options.replica_lock_reconcile || options.data_movement {
            options.replica_lock_reconcile = true;
        }
        // Public overwrites need all pools for Object Lock. Unaddressed replica
        // callbacks retain their set-local reads unless reconciliation is needed.
        if options.replica_object_info.is_none() && (options.replica_lock_reconcile || !options.replication_request) {
            options.replica_object_info = Some(method_value!(self.arc(), replica_object_info, (ctx, bucket, object, options), (&ctx, &bucket, &object, options)));
        }
        options.replica_content_guard = Some(self.replica_content_guard());
    }

// A prefix is deleted by force in every pool: the sets of a pool answer a prefix delete with Ok whatever their drives did
    // (ErasureSets::delete_object deletes it best effort), so there is no failure to return.
    pub async fn delete_prefix(&self, ctx: &Ctx, bucket: &str, prefix: &str) {
        for pool in self.server_pools.iter() {
            let _ = pool.delete_object(ctx, bucket, prefix, ObjectOptions { delete_prefix: true, ..Default::default() }).await;
        }
    }

pub async fn delete_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        let mut ctx = ctx.clone();
        let options = options;
        let _obj_info = ObjectInfo::default();
        check_del_obj_args(&ctx, self.sys(), bucket, object)?;
        if (options.delete_all_versions || options.delete_all_authorize.is_some())
            && let Err(error) = options.delete_all_invalid() {
                return Err(InvalidArgument { bucket: bucket.to_string(), object: object.to_string(), err: Some(error.into()), ..Default::default() }.into());
            }
        // A lifecycle expiry removes all versions of one key as a purge of all
        // versions. A prefix delete would also remove the keys under it.
        if options.delete_prefix && options.expiration.expire {
            return Err(InvalidArgument { bucket: bucket.to_string(), object: object.to_string(), err: Some(anyhow!("a lifecycle expiry never deletes a prefix").into()), ..Default::default() }.into());
        }

        let mut object = object.to_string();
        if !options.delete_prefix {
            // DeletePrefix handles dir object encoding differently.
            object = encode_dir_object(&object);
        }

        // Serialize logical deletion with the writes and metadata updates of the
        // object: take the lock they take (see NewObjectNSLock). With one pool
        // that is the object's own erasure set, which is where PutObject,
        // multipart commit and the metadata updates lock, so a pool whose sets
        // use different hosts still excludes them. With several pools it is the
        // pools lock, as before. Exact-key deletes that use prefix deletion
        // (DeletePrefixObject) are deletes of one object. A true prefix deletion
        // keeps the pools lock on the prefix name, which never covered the
        // objects below it.
        //
        // Nodes that still run a release before this routing lock single-pool
        // deletes and copies in the first set. In a pool whose sets use different
        // hosts they do not exclude the deletes and copies of updated nodes, nor
        // their writes, so such a pool must not run mixed versions.
        let lk: Arc<dyn RWLocker>;
        if options.delete_prefix && !options.delete_prefix_object {
            lk = self.new_ns_lock(bucket, &[&object]);
        } else {
            lk = self.new_object_ns_lock(bucket, &object);
        }
        let lkctx = lk.get_lock(&ctx, &self.deps.delete_operation_timeout).await?;
        ctx = lkctx.context();
        let res = self.delete_object_with_barrier(&ctx, bucket, &object, options).await;
        lk.unlock_exclusive(lkctx); // defer lk.Unlock(lkctx)
        res
    }
}
