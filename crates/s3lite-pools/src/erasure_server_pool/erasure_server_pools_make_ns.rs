use crate::prelude::*;
use crate::*;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ctx::Ctx;
use crate::domain::kernel::bucketname;
use futures::future::join_all;
use crate::admin_types;
use crate::erasure_server_pool::erasure_server_pools::ErasureServerPools;
use crate::erasure_server_pool::delete_marker::{delete_marker_read_error, hand_over_read_lock};
use crate::erasure_server_pool::scan_shared::ScanShared;

impl ErasureServerPools {
pub async fn ns_scanner(&self, ctx: &Ctx, updates: tokio::sync::mpsc::Sender<DataUsageInfo>, want_cycle: u32, heal_scan_mode: admin_types::HealScanMode) -> Result<()> {
        // Updates must be closed before we return.
        // defer xioutil.SafeClose(updates) -- dropped on return

        let ctx = ctx.child(); // context.WithCancel(ctx)
        // defer cancel()
        let res = self.scan_all_sets(&ctx, &updates, want_cycle, heal_scan_mode).await;
        ctx.cancel();
        res
    }

pub(super) async fn scan_all_sets(&self, ctx: &Ctx, updates: &tokio::sync::mpsc::Sender<DataUsageInfo>, want_cycle: u32, heal_scan_mode: admin_types::HealScanMode) -> Result<()> {
        let all_buckets = self.list_buckets(ctx, BucketOptions::default()).await?;

        if all_buckets.is_empty() {
            let _ = updates.send(DataUsageInfo::default()).await; // no buckets found update data usage to reflect latest state
            return Ok(());
        }
        let total_results: usize = self.server_pools.iter().map(|pool| pool.sets.len()).sum();
        let shared = ScanShared {
            ctx: ctx.clone(),
            all_buckets,
            results: parking_lot::Mutex::new(vec![DataUsageCache::default(); total_results]),
            first_err: parking_lot::Mutex::new(None),
        };
        // Collect for each set in serverPools.
        let scans = join_all(self.server_pools.iter().flat_map(|pool| pool.sets.iter()).enumerate().map(|(index, set)| shared.scan_set(index, set, want_cycle, heal_scan_mode)));
        let (closer, closer_rx) = tokio::sync::mpsc::channel::<tokio::sync::oneshot::Sender<()>>(1);
        let waiter = async {
            scans.await; // wg.Wait()
            shared.finish_updates(&closer).await;
        };
        tokio::join!(shared.update_until_done(updates, closer_rx), waiter);
        let first_err = shared.first_err.lock().take();
        first_err.map_or(Ok(()), Err)
    }

// MakeBucket - creates a new bucket across all serverPools simultaneously
    // even if one of the sets fail to create buckets, we proceed all the successful
    // operations.
    pub async fn make_bucket(&self, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        let mut ctx = ctx.clone();
        let mut lock: Option<(Arc<dyn RWLocker>, LockContext)> = None;
        // Verify if bucket is valid.
        if !self.sys().is_meta_bucket(bucket) {
            // (the name the volume that is open reserves for its server: the original refuses it too, and its server must go on
            // reading the volume; on the native volume of a profile that fell back to it, that is the native name)
            if bucketname::validate_strict(bucket).is_err() || self.sys().reserves(bucket) {
                return Err(BucketNameInvalid { bucket: bucket.to_string(), ..Default::default() }.into());
            }

            if !options.no_lock {
                // Lock the bucket name before creating.
                let lk = self.new_ns_lock(self.sys().tmp(), &[&format!("{bucket}.lck")]);
                let lkctx = lk.get_lock(&ctx, &self.deps.operation_timeout).await?;

                ctx = lkctx.context();
                lock = Some((lk, lkctx)); // defer lk.Unlock(lkctx)
            }
        }
        let res = self.make_bucket_locked(&ctx, bucket, options).await;
        if let Some((lk, lkctx)) = lock {
            lk.unlock_exclusive(lkctx);
        }
        res
    }

// body of MakeBucket after the (deferred) bucket-name lock was taken
    pub async fn make_bucket_locked(&self, ctx: &Ctx, bucket: &str, options: MakeBucketOptions) -> Result<()> {
        let obj_api: Arc<dyn ObjectLayer> = self.arc();
        if let Err(error) = self.s3_peer.make_bucket(ctx, bucket, options.clone()).await {
            if s3lite_errkit::find::<_, BucketExists>(&error).is_none() {
                // Delete created buckets, ignoring errors.
                let _ = self.delete_bucket(&Ctx::background(), bucket, DeleteBucketOptions {
                    no_lock: true,
                    no_recreate: true,
                    ..Default::default()
                }).await;
            }
            return Err(error);
        }

        if self.sys().is_meta_bucket(bucket) {
            let mut metadata = new_bucket_metadata(bucket);
            metadata.set_created_at(options.created_at);
            if let Err(error) = metadata.save(self.deps.host, &Ctx::background(), &obj_api).await {
                return Err(to_object_err(error, &[bucket]));
            }
            self.deps.buckets.bucket_metadata_sys.set(bucket, metadata);
            return Ok(());
        }

        let (ctx, unlock) = match lock_bucket_metadata(self.deps.app, ctx, &obj_api, bucket).await {
            Ok(locked) => locked,
            Err(error) => return Err(to_object_err(error, &[bucket])),
        };
        let created = self.save_new_bucket_metadata(ctx.clone(), bucket.to_string(), options, obj_api).await;
        unlock();
        created.map_err(|error| to_object_err(error, &[bucket]))
    }

// Saves the metadata of a bucket that was just made, under the lock of the bucket metadata.
    pub(super) async fn save_new_bucket_metadata(&self, ctx: Ctx, bucket: String, options: MakeBucketOptions, obj_api: Arc<dyn ObjectLayer>) -> Result<()> {
        let mut metadata = new_bucket_metadata(&bucket);
        if options.force_create {
            metadata = load_bucket_metadata_parse(self.deps.app, &ctx, &obj_api, &bucket, true).await?;
        }
        if msgp::time_is_wire_zero(&metadata.created) {
            metadata.set_created_at(options.created_at);
        }
        if options.lock_enabled {
            // The only failure of it is the serialization of a versioning configuration, which cannot fail.
            enable_peer_bucket_versioning(&mut metadata, true).unwrap_or_default();
            if metadata.object_lock_config_xml.is_empty() {
                metadata.object_lock_config_xml = ENABLED_BUCKET_OBJECT_LOCK_CONFIG.to_vec();
                metadata.object_lock_config_updated_at = metadata.created;
            }
        }
        if options.versioning_enabled {
            enable_peer_bucket_versioning(&mut metadata, options.lock_enabled).unwrap_or_default();
        }
        metadata.save(self.deps.host, &bg_context(&ctx), &obj_api).await?;
        self.deps.buckets.bucket_metadata_sys.set(&bucket, metadata);
        Ok(())
    }

pub async fn get_object_n_info(&self, ctx: &Ctx, object: ObjectRef<'_>, request: ReadRequest, options: ObjectOptions) -> Result<GetObjectReader> {
        let ObjectRef { bucket, object } = object;
        check_get_obj_args(ctx, self.sys(), bucket, object)?;

        // This is a special call attempted first to check for SOS-API calls.
        if let Ok(reader) = veeam_sosapi_get_object(VeeamHost { buckets: self.deps.buckets, api: self }, ctx, ObjRef { bucket, object }, request.rs.as_ref(), options.clone()).await {
            return Ok(reader);
        }

        // reset any error to 'nil' and any reader to be 'nil'

        let object = encode_dir_object(object);

        if self.single_pool() {
            return self.server_pools[0].get_object_n_info(ObjectRef::new(bucket, &object), request.rs.as_ref(), &request.headers, options).await;
        }

        // Acquire lock
        let (ctx, unlock) = self.lock_for_read(ctx, ObjectRef::new(bucket, &object), &options).await?;

        // defer func() { if unlockOnDefer { nsUnlocker() } }() -- the lock is released here, or by the reader
        let read = self.read_latest(&ctx, ObjectRef::new(bucket, &object), request, options).await;
        hand_over_read_lock(unlock, read)
    }

// Takes the read lock of the object unless the caller holds a lock; returns the context of the lock, and how to
    // release it.
    pub(super) async fn lock_for_read(&self, ctx: &Ctx, object: ObjectRef<'_>, options: &ObjectOptions) -> Result<(Ctx, Option<Box<dyn FnOnce() + Send>>)> {
        if options.no_lock {
            return Ok((ctx.clone(), None));
        }
        let lock = self.new_ns_lock(object.bucket, &[object.object]);
        let lkctx = lock.get_r_lock(ctx, &self.deps.operation_timeout).await?;
        let lock_ctx = lkctx.context();
        Ok((lock_ctx, Some(Box::new(move || lock.r_unlock(lkctx)))))
    }

// Reads the latest version from the pool that holds it; the caller holds the lock of the object.
    pub(super) async fn read_latest(&self, ctx: &Ctx, object: ObjectRef<'_>, request: ReadRequest, options: ObjectOptions) -> Result<GetObjectReader> {
        let mut options = options;
        let check_precond_fn = options.check_precond_fn.take();
        // opts.CheckPrecondFn = nil -- do not need to apply pre-conditions at lower layer.
        options.no_lock = true; // no locks needed at lower levels for getObjectInfo()
        let (obj_info, pool_index, err) = self.get_latest_object_info_with_idx(ctx, object.bucket, object.object, options.clone()).await;
        if let Some(err) = err {
            if obj_info.delete_marker {
                return Err(delete_marker_read_error(object, &options.version_id, obj_info));
            }
            return Err(err);
        }

        // check preconditions before reading the stream.
        if let Some(check_precond_fn) = &check_precond_fn
            && check_precond_fn(obj_info.clone()).await
        {
            return Err(PreConditionFailed::default().into());
        }

        options.no_lock = true;
        self.server_pools[pool_index as usize].get_object_n_info(object, request.rs.as_ref(), &request.headers, options).await
    }
}
