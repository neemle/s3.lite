use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::internal::bucket::lifecycle;
use crate::erasure_server_pool_lifecycle::version_lock::{group_copies_by_version_id, lifecycle_not_applicable, logical_version};
use crate::erasure_server_pool_lifecycle::lifecycle_all_pools::LifecycleAllPools;
use crate::erasure_server_pool_lifecycle::migration_history::MigrationHistory;

#[cfg(test)]
#[path = "pools_lifecycle_tests.rs"]
pub(super) mod pools_lifecycle_tests;

impl ErasureServerPools {
// lifecycleEventsAllPools returns the versions of object in all pools,
    // newest first, and the lifecycle event of each as the scanner evaluates it
    // on them. A version with copies in several pools, as an interrupted move
    // leaves it, counts once, and so do other writes of its version ID.
    // (Go returns ([]ObjectInfo, []lifecycle.Event, error); the error is the Option here.)
    pub async fn lifecycle_events_all_pools(&self, ctx: &Ctx, bucket: &str, object: &str) -> (Vec<ObjectInfo>, Vec<lifecycle::Event>, Option<Error>) {
        match self.evaluate_all_pools(ctx, bucket, object).await {
            Ok((versions, events)) => (versions, events, None),
            Err(err) => (Vec::new(), Vec::new(), Some(err)),
        }
    }

async fn evaluate_all_pools(&self, ctx: &Ctx, bucket: &str, object: &str) -> Result<(Vec<ObjectInfo>, Vec<lifecycle::Event>)> {
        let lifecycle_config = match self.deps.ilm.lifecycle_sys().get_value(bucket).await {
            Ok(lifecycle_config) => lifecycle_config,
            Err(err) if s3lite_errkit::has(&err, &BucketLifecycleNotFound { bucket: bucket.to_string(), ..Default::default() }) => return Err(lifecycle_not_applicable()),
            Err(err) => return Err(err),
        };
        let retention = self.deps.buckets.bucket_object_lock_sys.get_value(bucket).await?;
        let replication_config = get_replication_config(self.deps.buckets, ctx, bucket).await?;
        let evaluator = lifecycle::new_evaluator(lifecycle_config.clone()).with_lock_retention(Some(retention)).with_replication_config(replication_config);

        let groups = self.version_copies(ctx, bucket, object).await?;
        let version_count = groups.len();
        let mut object_infos: Vec<ObjectInfo> = Vec::with_capacity(version_count);
        let mut object_opts: Vec<lifecycle::ObjectOpts> = Vec::with_capacity(version_count);
        for (position, copies) in groups.into_iter().enumerate() {
            let mut object_info = logical_version(&evaluator, copies)?;
            object_info.is_latest = position == 0;
            object_info.num_versions = version_count as _;
            object_info.successor_mod_time = object_infos.last().map_or_else(time_zero, |newer: &ObjectInfo| newer.mod_time);
            object_opts.push(object_info.to_lifecycle_opts());
            object_infos.push(object_info);
        }
        let events = evaluator.eval(&object_opts, s3lite_time::Timestamp::now());
        Ok((object_infos, events))
    }

// The versions of object in every pool, grouped by version ID, newest first.
    async fn version_copies(&self, ctx: &Ctx, bucket: &str, object: &str) -> Result<Vec<Vec<PoolObjInfo>>> {
        // TODO(port): Go uses goroutines + WaitGroup; emulated with join_all
        let results: Vec<Result<Vec<FileInfo>>> = futures::future::join_all(self.server_pools.iter().map(|pool| {
            let set = pool.get_hashed_set(object);
            async move {
                set.object_versions(ctx, bucket, object).await
            }
        })).await;
        let pool_versions = results.into_iter().collect::<Result<Vec<Vec<FileInfo>>>>()?;

        let versioning = self.deps.buckets.bucket_versioning_sys.get_value(bucket).await.ok();
        let versioned = versioning.as_ref().is_some_and(|versioning| versioning.versioned(&decode_dir_object(object)));
        let mut copies: Vec<PoolObjInfo> = Vec::new();
        for (pool, versions) in pool_versions.iter().enumerate() {
            for file_info in versions {
                copies.push(PoolObjInfo { index: pool, obj_info: file_info.to_object_info(&HostDecrypter(self.deps.host), bucket, object, versioned), ..Default::default() });
            }
        }
        // Each pool lists its versions newest first. On equal times the lower
        // pool comes first, as reads choose it.
        copies.sort_by(|left, right| right.obj_info.mod_time.cmp(&left.obj_info.mod_time));
        Ok(group_copies_by_version_id(copies))
    }
}

impl ErasureServerPools {
// checkExpiryAllPools returns nil when the ILM expiry that opts describe
    // still applies to object with the versions it has in all pools, see
    // lifecycleAllPools.expiryApplies, and the Object Lock state with which it
    // approved the expiry of a version.
    pub async fn check_expiry_all_pools(&self, ctx: &Ctx, bucket: &str, object: &str, options: &ObjectOptions) -> Result<ObjectLockState> {
        let all = LifecycleAllPools::load(self, ctx, bucket, object).await;
        all.expiry_applies(bucket, object, options)?;
        Ok(all.protection(&options.version_id))
    }
}

impl ErasureServerPools {
// expiryNeedsAllPools reports whether an ILM expiry in opts deletes or hides
    // versions by a rule that depends on the other versions of the object. A
    // restored copy expires by its own restore date. Without versions each copy
    // of an object is a write of its own, and a set rechecks the rule on its
    // copy (deleteObjectFromAllPools).
    pub fn expiry_needs_all_pools(&self, options: &ObjectOptions) -> bool {
        if !options.expiration.expire || self.single_pool() || options.transition.expire_restored {
            return false;
        }
        options.delete_prefix || !options.version_id.is_empty() || options.versioned || options.version_suspended
    }
}

impl ErasureServerPools {
// The options with which the expiry of a version, which a decommission or rebalance walk decided, would delete it;
    // see applyExpiryOnNonTransitionedObjects and expireTransitionedObject.
    async fn migration_expiry_options(&self, object_info: &ObjectInfo, event: &lifecycle::Event) -> ObjectOptions {
        let mut options = ObjectOptions {
            expiration: ExpirationOptions { expire: true, ..Default::default() },
            versioned: self.deps.buckets.bucket_versioning_sys.prefix_enabled(&object_info.bucket, &object_info.name).await,
            version_suspended: self.deps.buckets.bucket_versioning_sys.prefix_suspended(&object_info.bucket, &object_info.name).await,
            ..Default::default()
        };
        if event.action.delete_versioned() {
            options.version_id = object_info.version_id.clone();
        }
        options.transition.expire_restored = event.action.delete_restored();
        options
    }

// migrationExpiryApplies reports whether the ILM expiry evt, which a
    // decommission or rebalance decided for oi on the versions of the pool it
    // walks, applies with the versions of the object in all pools too. Only then
    // may the walk leave the version to the expiry instead of moving it. A
    // version that is the latest in the walked pool can be a noncurrent version
    // of the object, and a delete marker alone in that pool can hide versions in
    // another one. Such a version is moved like any other, and the scanner
    // applies the rule in the pool that holds the object then.
    //
    // The walk reads the history of a key once, into history, for the prechecks of all
    // its versions: this decides only whether a version moves or is left to the
    // expiry, which reads the history again under the object lock before it
    // deletes anything. A read error is kept, so every due version of that key
    // moves.
    pub async fn migration_expiry_applies(&self, ctx: &Ctx, object_info: &ObjectInfo, event: &lifecycle::Event, history: &mut MigrationHistory) -> bool {
        let mut options = self.migration_expiry_options(object_info, event).await;
        if event.action.delete_all() {
            // A whole-key purge cannot handle any live tier revision, including
            // one hidden by a duplicate-version merge or a minority drive. Move
            // these versions instead, retaining their remote cleanup ownership.
            history.load_tier(ctx, self, &object_info.bucket, &object_info.name).await;
            if history.tier_blocked {
                return false;
            }
            options.delete_prefix = true;
        }
        if !self.expiry_needs_all_pools(&options) {
            return true;
        }
        let object = encode_dir_object(&object_info.name);
        if !history.loaded {
            history.all = LifecycleAllPools::load(self, ctx, &object_info.bucket, &object).await;
            history.loaded = true;
        }
        history.all.expiry_applies(&object_info.bucket, &object, &options).is_ok()
    }
}
