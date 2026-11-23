use crate::prelude::*;
use crate::*;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ctx::Ctx;
use crate::internal::config::storageclass;
use crate::internal::logger;
use futures::future::join_all;
use crate::admin_types;
use crate::s3_client::pkg::tags;
use crate::erasure_server_pool::erasure_server_pools::ErasureServerPools;
use crate::erasure_server_pool::constants::VMWARE;
use crate::erasure_server_pool::set_health::SetHealth;
use crate::erasure_server_pool::health_report::HealthReport;

impl ErasureServerPools {
// Health - returns current status of the object layer health,
    // provides if write access exists across sets, additionally
    // can be used to query scenarios if health may be lost
    // if this node is taken down by an external orchestrator.
    pub async fn health(&self, ctx: &Ctx, options: HealthOptions) -> HealthResult {
        let req_info = Arc::new(logger::ReqInfo::default());
        req_info.append_tags("maintenance", &options.maintenance.to_string());

        let storage_info = self.storage_info(ctx, false).await;
        let (sets, drives_healing) = self.count_set_drives(&storage_info.disks, options.maintenance);

        let log_ctx = logger::set_req_info(ctx, req_info);
        // Check if disks are healing on in-case of VMware vsphere deployments.
        if options.maintenance && options.deployment_type == VMWARE
            && drives_healing > 0 {
                healing_log_if(&log_ctx, Some(&anyhow!("Total drives to be healed {drives_healing}")), &[]);
            }

        let using_defaults = self.deps.storage_class.snapshot().get_parity_for_sc(storageclass::STANDARD) < 0;
        let mut report = HealthReport::new(log_ctx, &options, &self.backend_info(), using_defaults);
        for (pool_idx, pool_sets) in sets.iter().enumerate() {
            for (set_idx, set) in pool_sets.iter().enumerate() {
                report.record_set(pool_idx, set_idx, set);
            }
        }
        report.finish(drives_healing)
    }

// The drives that are online and healing in each erasure set, and the number of drives healing.
    pub(super) fn count_set_drives(&self, disks: &[admin_types::Disk], maintenance: bool) -> (Vec<Vec<SetHealth>>, i32) {
        let mut sets: Vec<Vec<SetHealth>> = self.server_pools.iter().map(|pool| vec![SetHealth::default(); pool.sets.len()]).collect();
        let mut drives_healing = 0;
        for disk in disks {
            if maintenance && self.deps.drives.contains(&disk.endpoint) {
                continue;
            }

            if disk.pool_index > -1 && disk.set_index > -1 && disk.state == admin_types::DRIVE_STATE_OK {
                drives_healing += sets[disk.pool_index as usize][disk.set_index as usize].add_drive(disk.healing);
            }
        }
        (sets, drives_healing)
    }

// PutObjectMetadata - replace or add tags to an existing object
    pub async fn put_object_metadata(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        let mut ctx = ctx.clone();
        let object = encode_dir_object(object);
        if self.single_pool() {
            return self.server_pools[0].put_object_metadata(&ctx, bucket, &object, options).await;
        }

        let mut lock: Option<(Arc<dyn RWLocker>, LockContext)> = None;
        if !options.no_lock {
            // Lock the object before updating metadata.
            let lk = self.new_ns_lock(bucket, &[&object]);
            let lkctx = lk.get_lock(&ctx, &self.deps.operation_timeout).await?;
            ctx = lkctx.context();
            lock = Some((lk, lkctx)); // defer lk.Unlock(lkctx)
        }

        let res = self.update_pool_metadata(&ctx, bucket, &object, options).await;
        if let Some((lk, lkctx)) = lock {
            lk.unlock_exclusive(lkctx);
        }
        res
    }

// PutObjectTags - replace or add tags to an existing object
    pub async fn put_object_tags(&self, ctx: &Ctx, object: ObjectRef<'_>, tags: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        let mut ctx = ctx.clone();
        let bucket = object.bucket;
        let object = encode_dir_object(object.object);
        if self.single_pool() {
            return self.server_pools[0].put_object_tags(ObjectRef::new(bucket, &object), tags, options).await;
        }

        let mut lock: Option<(Arc<dyn RWLocker>, LockContext)> = None;
        if !options.no_lock {
            // Lock the object before updating tags.
            let lk = self.new_ns_lock(bucket, &[&object]);
            let lkctx = lk.get_lock(&ctx, &self.deps.operation_timeout).await?;
            ctx = lkctx.context();
            lock = Some((lk, lkctx)); // defer lk.Unlock(lkctx)
        }

        let res = self.put_object_tags_locked(&ctx, ObjectRef::new(bucket, &object), tags, options).await;
        if let Some((lk, lkctx)) = lock {
            lk.unlock_exclusive(lkctx);
        }
        res
    }

// body of PutObjectTags after the (deferred) object lock was taken
    pub async fn put_object_tags_locked(&self, ctx: &Ctx, object: ObjectRef<'_>, tags: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        let ObjectRef { bucket, object } = object;
        let mut options = options;
        let copies = self.metadata_pool_infos(ctx, bucket, object, options.clone()).await?;
        // Ordinary reads and replication can return any owning pool. Persist one
        // revision beyond all copies, so the returned value and every pool agree.
        let ts_key = tagging_timestamp_key();
        let mut stamp = options.user_defined.get(&ts_key).cloned().unwrap_or_default();
        if !stamp.is_empty() {
            for copy in copies.iter() {
                stamp = monotonic_metadata_timestamp(&stamp, copy.obj_info.user_defined.get(&ts_key).map_or("", std::string::String::as_str));
            }
            options.user_defined = clone_mss(&options.user_defined);
            options.user_defined.insert(ts_key.clone(), stamp);
        }
        options.no_lock = true;
        options.version_id = migration_version_key(&copies[0].obj_info.version_id);
        let mut primary = ObjectInfo::default();
        for copy in copies.iter() {
            let tagged = self.server_pools[copy.index].put_object_tags(ObjectRef::new(bucket, object), tags, options.clone()).await?;
            if copy.index == copies[0].index {
                primary = tagged;
            }
        }
        Ok(primary)
    }

// DeleteObjectTags - delete object tags from an existing object
    pub async fn delete_object_tags(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        self.put_object_tags(ctx, ObjectRef::new(bucket, object), "", options).await
    }

// GetObjectTags - get object tags from an existing object
    pub async fn get_object_tags(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<tags::Tags> {
        let object = encode_dir_object(object);
        if self.single_pool() {
            return self.server_pools[0].get_object_tags(ctx, bucket, &object, options).await;
        }

        let object_info = self.get_object_info(ctx, bucket, &object, options).await?;

        tags::parse_object_tags(&object_info.user_tags)
    }

// TransitionObject - transition object content to target tier.
    pub async fn transition_object(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        let mut ctx = ctx.clone();
        let mut options = options;
        let object = encode_dir_object(object);
        if self.single_pool() {
            return self.server_pools[0].transition_object(&ctx, bucket, &object, options).await;
        }

        let mut lock: Option<(Arc<dyn RWLocker>, LockContext)> = None;
        if !options.no_lock {
            // Acquire write lock before starting to transition the object.
            let lk = self.new_ns_lock(bucket, &[&object]);
            let lkctx = lk.get_lock(&ctx, &self.deps.delete_operation_timeout).await?;
            ctx = lkctx.context();
            lock = Some((lk, lkctx)); // defer lk.Unlock(lkctx)
        }

        // Avoid transitioning an object from a pool being decommissioned.
        options.skip_decommissioned = true;
        options.no_lock = true;
        let res = self.transition_in_pool(&ctx, bucket, &object, options).await;
        if let Some((lk, lkctx)) = lock {
            lk.unlock_exclusive(lkctx);
        }
        res
    }

pub(super) async fn transition_in_pool(&self, ctx: &Ctx, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        let index = self.get_pool_idx_existing_with_opts(ctx, bucket, object, options.clone()).await?;

        self.server_pools[index as usize].transition_object(ctx, bucket, object, options).await
    }

pub async fn check_abandoned_parts(&self, ctx: &Ctx, bucket: &str, object: &str, options: admin_types::HealOpts) -> Result<()> {
        let mut ctx = ctx.clone();
        let mut options = options;
        let object = encode_dir_object(object);
        if self.single_pool() {
            return self.server_pools[0].check_abandoned_parts(&ctx, bucket, &object, options).await;
        }
        // Several pools: remove abandoned data under the pools lock, which every
        // write of the object takes, as healObjectInPool does. The lock of one
        // pool's set would not exclude a write that has moved its data directory
        // in place but not yet published the metadata that references it, such
        // as a native restore's commit.
        let mut lock: Option<(Arc<dyn RWLocker>, LockContext)> = None;
        if options.remove && !options.dry_run && !options.no_lock {
            let lk = self.new_object_ns_lock(bucket, &object);
            let lkctx = lk.get_lock(&ctx, &self.deps.operation_timeout).await?;
            ctx = lkctx.context();
            lock = Some((lk, lkctx)); // defer lk.Unlock(lkctx)
            options.no_lock = true;
        }
        let errs = self.abandoned_parts_errors(&ctx, ObjectRef::new(bucket, &object), &options).await;
        if let Some((lk, lkctx)) = lock {
            lk.unlock_exclusive(lkctx);
        }
        // for _, err := range errs { return err }
        errs.into_iter().next().flatten().map_or(Ok(()), Err)
    }

// The failure of the check of each pool; the pools that are suspended are not asked.
    pub(super) async fn abandoned_parts_errors(&self, ctx: &Ctx, object: ObjectRef<'_>, options: &admin_types::HealOpts) -> Vec<Option<Error>> {
        let mut errs: Vec<Option<Error>> = (0..self.server_pools.len()).map(|_| None).collect();
        let mut futs = Vec::new();
        for (index, pool) in self.server_pools.iter().enumerate() {
            if self.is_suspended(index) {
                continue;
            }
            let options = options.clone();
            futs.push(async move {
                let checked = pool.check_abandoned_parts(ctx, object.bucket, object.object, options).await;
                (index, checked.err().filter(|err| !is_err_object_not_found(err) && !is_err_version_not_found(err)))
            });
        }
        for (index, err) in join_all(futs).await {
            errs[index] = err;
        }
        errs
    }

// DecomTieredObject - moves tiered object to another pool during decommissioning.
    pub async fn decom_tiered_object(&self, ctx: &Ctx, object: ObjectRef<'_>, file_info: FileInfo, options: ObjectOptions) -> Result<()> {
        let mut ctx = ctx.clone();
        let mut options = options;
        let bucket = object.bucket;
        let object = encode_dir_object(object.object);
        if self.single_pool() {
            return Err(anyhow!("error decommissioning {bucket}/{object}"));
        }
        let mut lock: Option<(Arc<dyn RWLocker>, LockContext)> = None;
        if !options.no_lock {
            let ns = self.new_ns_lock(bucket, &[&object]);
            let lkctx = ns.get_lock(&ctx, &self.deps.operation_timeout).await?;
            ctx = lkctx.context();
            lock = Some((ns, lkctx)); // defer ns.Unlock(lkctx)
            options.no_lock = true;
        }
        let res = self.decom_tiered_object_locked(&ctx, ObjectRef::new(bucket, &object), file_info, options).await;
        if let Some((ns, lkctx)) = lock {
            ns.unlock_exclusive(lkctx);
        }
        res
    }
}
