use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::internal::cachevalue;
use futures::future::join_all;
use crate::admin_types;
use crate::erasure_server_pool::erasure_server_pools::ErasureServerPools;
use crate::erasure_server_pool::constants::LIST_BUCKETS_CACHE;
use crate::erasure_server_pool::walk_cancel::WalkCancel;
use crate::erasure_server_pool::set_listing::SetListing;
use crate::erasure_server_pool::walk_results::WalkResults;
use crate::erasure_server_pool::entry_converter::EntryConverter;
use crate::erasure_server_pool::listing_merge::ListingMerge;
use crate::erasure_server_pool::entry_healer::EntryHealer;
use crate::erasure_server_pool::heal_run::HealRun;

impl ErasureServerPools {
// List all buckets from one of the serverPools, we are not doing merge
    // sort here just for simplification. As per design it is assumed
    // that all buckets are present on all serverPools.
    pub async fn list_buckets(&self, ctx: &Ctx, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        if options.cached {
            self.init_buckets_cache(options);
            return LIST_BUCKETS_CACHE.get_async().await;
        }

        let mut buckets = self.s3_peer.list_buckets(ctx, options.clone()).await?;

        if !options.no_metadata {
            self.apply_created_at(&mut buckets).await;
        }
        Ok(buckets)
    }

pub(super) fn init_buckets_cache(&self, options: BucketOptions) {
        let pools = self.arc();
        // The cachevalue update function is async (Go passes a context); it is awaited by GetAsync.
        LIST_BUCKETS_CACHE.init_once_async(Duration::from_secs(1),
            cachevalue::Opts { return_last_good: true, no_wait: true, ..Default::default() },
            Arc::new(move || -> futures::future::BoxFuture<'static, Result<Vec<BucketInfo>>> {
                let (pools, options) = (pools.clone(), options.clone());
                Box::pin(async move { pools.list_buckets_for_cache(options).await })
            }),
        );
    }

pub(super) async fn list_buckets_for_cache(&self, options: BucketOptions) -> Result<Vec<BucketInfo>> {
        let ctx = Ctx::background();
        // context.WithTimeout(ctx, 5*time.Second)
        let listed = tokio::time::timeout(Duration::from_secs(5), self.s3_peer.list_buckets(&ctx, options.clone())).await;
        let mut buckets = match listed {
            Err(_) => return Err(anyhow!("context deadline exceeded")),
            Ok(listed) => listed?,
        };
        if !options.no_metadata {
            self.apply_created_at(&mut buckets).await;
        }
        Ok(buckets)
    }

// Takes the creation time of each bucket from its metadata.
    pub(super) async fn apply_created_at(&self, buckets: &mut [BucketInfo]) {
        for bucket in buckets {
            if let Ok(created_at) = self.deps.buckets.bucket_metadata_sys.created_at(&bucket.name).await {
                bucket.created = created_at;
            }
        }
    }

pub async fn heal_format(&self, ctx: &Ctx, dry_run: bool) -> Result<admin_types::HealResultItem> {
        // Acquire lock on format.json
        let format_lock = self.new_ns_lock(self.sys().meta(), &[FORMAT_CONFIG_FILE]);
        let lkctx = format_lock.get_lock(ctx, &self.deps.operation_timeout).await?;
        let ctx = lkctx.context();
        // defer formatLock.Unlock(lkctx)

        let healed = self.heal_pool_formats(&ctx, dry_run).await;
        format_lock.unlock_exclusive(lkctx);
        healed
    }

pub(super) async fn heal_pool_formats(&self, ctx: &Ctx, dry_run: bool) -> Result<admin_types::HealResultItem> {
        let mut healed = admin_types::HealResultItem {
            type_: admin_types::HEAL_ITEM_METADATA,
            detail: "disk-format".to_string(),
            ..Default::default()
        };

        let mut count_no_heal = 0;
        for pool in self.server_pools.iter() {
            let (result, err) = pool.heal_format(ctx, dry_run).await;
            match err {
                Some(err) if !s3lite_errkit::has(&err, &ErasureError::NoHealRequired) => {
                    healing_log_once_if(ctx, Some(&err), &["erasure-heal-format"]);
                    continue;
                }
                // Count ErasureError::NoHealRequired across all serverPools,
                // to return appropriate error to the caller
                Some(_) => count_no_heal += 1,
                None => {}
            }
            healed.disk_count += result.disk_count;
            healed.set_count += result.set_count;
            healed.before.drives.extend(result.before.drives.iter().cloned());
            healed.after.drives.extend(result.after.drives.iter().cloned());
        }

        // No heal returned by all serverPools, return ErasureError::NoHealRequired
        if count_no_heal == self.server_pools.len() {
            // TODO(port): Go returns r together with ErasureError::NoHealRequired
            return Err(anyhow::Error::new(ErasureError::NoHealRequired));
        }

        Ok(healed)
    }

pub async fn heal_bucket(&self, ctx: &Ctx, bucket: &str, options: admin_types::HealOpts) -> Result<admin_types::HealResultItem> {
        // .metadata.bin healing is not needed here, it is automatically healed via read() call.
        self.s3_peer.heal_bucket(ctx, bucket, options).await
    }
}

impl ErasureServerPools {
// Walk a bucket, optionally prefix recursively, until we have returned
    // all the contents of the provided bucket+prefix.
    pub async fn walk(&self, ctx: &Ctx, scope: BucketPrefix<'_>, results: tokio::sync::mpsc::Sender<ItemOrErr<ObjectInfo>>, options: WalkOptions) -> Result<()> {
        let BucketPrefix { bucket, prefix } = scope;
        if let Err(err) = check_list_objs_args(ctx, self.sys(), bucket, prefix, "") {
            drop(results); // xioutil.SafeClose(results)
            return Err(err);
        }
        let parent_ctx = ctx.clone();
        // context.WithCancelCause(ctx)
        let cancel = Arc::new(WalkCancel { ctx: ctx.child(), cause: parking_lot::Mutex::new(None) });
        let entries = match self.start_walk_listings(&cancel, scope, &options).await {
            Ok(entries) => entries,
            Err(err) => {
                drop(results); // xioutil.SafeClose(results)
                return Err(err);
            }
        };

        // Convert and filter merged entries.
        let (merged_tx, merged_rx) = tokio::sync::mpsc::channel::<MetaCacheEntry>(100);
        let versioning = self.deps.buckets.bucket_versioning_sys.get_value(bucket).await.ok();
        let (err_tx, err_rx) = tokio::sync::oneshot::channel::<Option<Error>>();
        let converter = EntryConverter {
            results: WalkResults { results, parent_ctx, cancel: cancel.clone() },
            bucket: bucket.to_string(),
            options,
            versioning,
            deps: self.deps.clone(),
        };
        tokio::spawn(converter.run(merged_rx, err_rx));
        let merge = ListingMerge { pools: self.arc(), cancel, bucket: bucket.to_string() };
        tokio::spawn(merge.run(entries, merged_tx, err_tx));

        Ok(())
    }

// Every erasure set of every pool, with the indices of its pool and of itself.
    pub(super) fn all_sets(&self) -> Vec<(usize, usize, Arc<ErasureObjects>)> {
        let mut sets = Vec::new();
        for (pool_idx, pool) in self.server_pools.iter().enumerate() {
            for (set_idx, set) in pool.sets.iter().enumerate() {
                sets.push((pool_idx, set_idx, set.clone()));
            }
        }
        sets
    }

// Starts the listing of every set of every pool, and returns the channels of their entries.
    pub(super) async fn start_walk_listings(&self, cancel: &Arc<WalkCancel>, scope: BucketPrefix<'_>, options: &WalkOptions) -> Result<Vec<tokio::sync::mpsc::Receiver<MetaCacheEntry>>> {
        let mut entries: Vec<tokio::sync::mpsc::Receiver<MetaCacheEntry>> = Vec::new();
        for (pool_idx, set_idx, set) in self.all_sets() {
            let (list_out, list_rx) = tokio::sync::mpsc::channel::<MetaCacheEntry>(1);
            entries.push(list_rx);
            let (disks, infos, _) = set.get_online_disks_with_healing_and_info(true).await;
            if disks.is_empty() {
                let err = anyhow!("Walk: no online disks found in (set:{} pool:{}) {}", set_idx, pool_idx, ErasureError::ReadQuorum);
                let err = s3lite_errkit::Shared::new(err);
                cancel.cancel(Some(err.error()));
                return Err(err.error());
            }
            let listing = SetListing {
                set,
                cancel: cancel.clone(),
                bucket: scope.bucket.to_string(),
                prefix: scope.prefix.to_string(),
                options: options.clone(),
                disks,
                infos,
                out: list_out,
            };
            tokio::spawn(listing.run());
        }
        Ok(entries)
    }
}

impl ErasureServerPools {
// List a prefix or a single object versions and heal
    pub async fn heal_objects(&self, ctx: &Ctx, scope: BucketPrefix<'_>, options: admin_types::HealOpts, heal_object_fn: HealObjectFn) -> Result<()> {
        let ctx = ctx.child(); // context.WithCancel(ctx)
        // defer cancel() -- see the end of the function

        let healer = Arc::new(EntryHealer { pools: self.arc(), ctx: ctx.clone(), options: options.clone(), heal_object_fn });
        let heal_entry: HealEntryFn = Arc::new(move |bucket: String, entry: MetaCacheEntry, scan_mode: admin_types::HealScanMode| {
            let healer = healer.clone();
            Box::pin(async move { healer.heal(bucket, entry, scan_mode).await })
        });

        let run = HealRun { ctx: &ctx, scope, options: &options, heal_entry };
        let mut pool_errs: Vec<Option<Error>> = Vec::new();
        for (index, erasure_set) in self.server_pools.iter().enumerate() {
            if options.pool.is_some_and(|wanted| wanted != index as i64) || self.is_suspended(index) {
                continue;
            }
            pool_errs.extend(run.heal_sets(erasure_set).await);
        }
        ctx.cancel();
        pool_errs.into_iter().flatten().next().map_or(Ok(()), Err)
    }

pub async fn heal_object(&self, ctx: &Ctx, object: ObjectRef<'_>, version_id: &str, options: admin_types::HealOpts) -> (admin_types::HealResultItem, Option<Error>) {
        let bucket = object.bucket;
        let object = encode_dir_object(object.object);

        let mut errs: Vec<Option<Error>> = (0..self.server_pools.len()).map(|_| None).collect();
        let mut results: Vec<admin_types::HealResultItem> = vec![admin_types::HealResultItem::default(); self.server_pools.len()];
        let mut futs = Vec::new();
        for (index, pool) in self.server_pools.iter().enumerate() {
            if self.is_suspended(index) {
                continue;
            }
            let object = &object;
            let options = options.clone();
            futs.push(async move {
                let (mut result, err) = self.heal_object_in_pool(ctx, &pool.get_hashed_set(object), HealTarget { object: ObjectRef::new(bucket, object), version_id }, options).await;
                result.object = decode_dir_object(&result.object);
                (index, result, err)
            });
        }
        for (index, result, err) in join_all(futs).await {
            errs[index] = err;
            results[index] = result;
        }

        reduce_heal_object_results(bucket, &object, version_id, results, errs)
    }

pub fn get_pool_and_set(&self, id: &str) -> Result<(i32, i32, i32)> {
        let sets = self.server_pools.iter().enumerate().flat_map(|(pool_idx, pool)| pool.format.erasure.sets.iter().enumerate().map(move |(set_idx, set)| (pool_idx, set_idx, set)));
        let located = sets.into_iter().find_map(|(pool_idx, set_idx, set)| set.iter().position(|disk_id| disk_id == id).map(|drive| (pool_idx as i32, set_idx as i32, drive as i32)));
        if let Some(located) = located {
            return Ok(located);
        }
        // fmt.Errorf("DriveID(%s) %w", id, StorageError::DiskNotFound): the sentinel stays in the chain (errors.Is)
        Err(anyhow::Error::from(StorageError::DiskNotFound).context(format!("DriveID({}) {}", id, StorageError::DiskNotFound)))
    }
}
