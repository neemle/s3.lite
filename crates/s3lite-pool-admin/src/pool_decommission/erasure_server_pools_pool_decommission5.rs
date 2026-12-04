use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::admin_types;

/// Methods of `ErasureServerPools` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureServerPoolsPoolDecommission5 {
    async fn get_decommission_pool_space_info(&self, index: i32) -> Result<PoolSpaceInfo>;
    async fn decommission_status(&self, _ctx: &Ctx, index: i32) -> Result<PoolStatus>;
    async fn reload_decommission_meta(&self, ctx: &Ctx) -> Result<()>;
    async fn cancel_decommission(&self, ctx: &Ctx, index: i32) -> Result<()>;
    // Saves the pool metadata and tells the other nodes to read it.
    async fn persist_pool_meta(&self, ctx: &Ctx) -> Result<()>;
    async fn decommission_failed(&self, ctx: &Ctx, index: i32) -> Result<()>;
    async fn complete_decommission(&self, ctx: &Ctx, index: i32) -> Result<()>;
    // Ends the decommission of a pool, with the change that mark does to its status, and cancels its routine.
    async fn finish_decommission(&self, ctx: &Ctx, index: i32, mark: fn(&mut PoolMeta, usize) -> bool) -> Result<()>;
    async fn get_buckets_to_decommission(&self, ctx: &Ctx) -> Result<Vec<DecomBucketInfo>>;
    async fn start_decommission(&self, ctx: &Ctx, indices: &[i32]) -> Result<()>;
    async fn prepare_decommission_buckets(&self, ctx: &Ctx, decom_buckets: &[DecomBucketInfo]) -> Result<()>;
}

impl ErasureServerPoolsPoolDecommission5 for ErasureServerPools {
    async fn get_decommission_pool_space_info(&self, index: i32) -> Result<PoolSpaceInfo> {
        if index < 0 {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }
        if index as usize + 1 > self.server_pools.len() {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }

        let mut info = self.server_pools[index as usize].storage_info(&Ctx::background()).await;
        info.backend = self.backend_info();

        let usable_total = get_total_usable_capacity(&info.disks, &info) as i64;
        let usable_free = get_total_usable_capacity_free(&info.disks, &info) as i64;
        Ok(PoolSpaceInfo {
            total: usable_total,
            free: usable_free,
            used: usable_total - usable_free,
        })
    }

    async fn decommission_status(&self, _ctx: &Ctx, index: i32) -> Result<PoolStatus> {
        if index < 0 {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }

        let pi = self.get_decommission_pool_space_info(index).await?;

        let _g = self.pool_meta_mutex.read().await;

        let mut pool_info = self.pool_meta.read().pools[index as usize].duplicate();
        if let Some(dec) = pool_info.decommission.as_mut() {
            dec.total_size = pi.total;
            dec.current_size = pi.free;
        } else {
            pool_info.decommission = Some(PoolDecommissionInfo {
                total_size: pi.total,
                current_size: pi.free,
                ..Default::default()
            });
        }
        Ok(pool_info)
    }

    async fn reload_decommission_meta(&self, ctx: &Ctx) -> Result<()> {
        let mut metadata = PoolMeta::default();

        metadata.load(ctx, self.server_pools[0].as_ref(), &self.server_pools).await?;

        let _g = self.pool_meta_mutex.write().await;

        *self.pool_meta.write() = metadata;
        Ok(())
    }

    async fn cancel_decommission(&self, ctx: &Ctx, index: i32) -> Result<()> {
        if index < 0 {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }

        if self.single_pool() {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }

        let _guard = self.pool_meta_mutex.write().await;

        let canceler = self.decommission_cancelers.lock()[index as usize].clone();
        let Some(canceler) = canceler else {
            // canceling a decommission before it started return an error.
            return Err(anyhow::Error::new(PoolOpError::DecommissionNotStarted));
        };

        // defer fn() // cancel any active thread.
        let res: Result<()> = async {
            let changed = self.pool_meta.write().decommission_cancel(index as usize);
            if changed {
                self.persist_pool_meta(ctx).await?;
            }
            Ok(())
        }.await;
        canceler.cancel();
        res
    }

    // Saves the pool metadata and tells the other nodes to read it.
    async fn persist_pool_meta(&self, ctx: &Ctx) -> Result<()> {
        let metadata = self.pool_meta.read().clone();
        metadata.save(ctx, &self.server_pools).await?;
        self.deps.notify.notification_sys.reload_pool_meta(ctx).await;
        Ok(())
    }

    async fn decommission_failed(&self, ctx: &Ctx, index: i32) -> Result<()> {
        self.finish_decommission(ctx, index, PoolMeta::decommission_failed).await
    }

    async fn complete_decommission(&self, ctx: &Ctx, index: i32) -> Result<()> {
        self.finish_decommission(ctx, index, PoolMeta::decommission_complete).await
    }

    // Ends the decommission of a pool, with the change that mark does to its status, and cancels its routine.
    async fn finish_decommission(&self, ctx: &Ctx, index: i32, mark: fn(&mut PoolMeta, usize) -> bool) -> Result<()> {
        if index < 0 {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }

        if self.single_pool() {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }

        let _guard = self.pool_meta_mutex.write().await;

        let changed = mark(&mut self.pool_meta.write(), index as usize);
        if !changed {
            return Ok(());
        }
        let canceler = self.decommission_cancelers.lock()[index as usize].clone();
        // defer fn() // cancel any active thread.
        let res = self.persist_pool_meta(ctx).await;
        if let Some(canceler) = canceler {
            canceler.cancel();
        }
        res
    }

    async fn get_buckets_to_decommission(&self, ctx: &Ctx) -> Result<Vec<DecomBucketInfo>> {
        let buckets = self.list_buckets(ctx, BucketOptions::default()).await?;

        // Buckets data are dispersed in multiple zones/sets, make
        // sure to decommission the necessary metadata.
        let mut decom_buckets: Vec<DecomBucketInfo> = vec![
            DecomBucketInfo {
                name: self.sys().meta().to_string(),
                prefix: SYS_CONFIG_PREFIX.to_string(),
            },
            DecomBucketInfo {
                name: self.sys().meta().to_string(),
                prefix: BUCKET_META_PREFIX.to_string(),
            },
        ];

        decom_buckets.extend(buckets.iter().map(|bucket| DecomBucketInfo { name: bucket.name.clone(), ..Default::default() }));
        Ok(decom_buckets)
    }

    async fn start_decommission(&self, ctx: &Ctx, indices: &[i32]) -> Result<()> {
        if indices.is_empty() {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }

        if self.single_pool() {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }

        let decom_buckets = self.get_buckets_to_decommission(ctx).await?;
        self.prepare_decommission_buckets(ctx, &decom_buckets).await?;

        let _guard = self.pool_meta_mutex.write().await;

        for index in indices {
            let space = self.get_decommission_pool_space_info(*index).await?;

            self.pool_meta.write().decommission(*index as usize, space)?;

            self.pool_meta.write().queue_buckets(*index as usize, &decom_buckets);
        }

        self.persist_pool_meta(ctx).await
    }

    async fn prepare_decommission_buckets(&self, ctx: &Ctx, decom_buckets: &[DecomBucketInfo]) -> Result<()> {
        for bucket in decom_buckets {
            let _ = self.heal_bucket(ctx, &bucket.name, admin_types::HealOpts::default()).await;
        }

        // Create .minio.sys/config, .minio.sys/buckets paths if missing,
        // this code is present to avoid any missing meta buckets on other
        // pools.
        for meta_bucket in [
            path_join(&[self.sys().meta(), SYS_CONFIG_PREFIX]),
            path_join(&[self.sys().meta(), BUCKET_META_PREFIX]),
        ] {
            if let Err(err) = self.make_bucket(ctx, &meta_bucket, MakeBucketOptions::default()).await
                && s3lite_errkit::find::<_, BucketExists>(&err).is_none()
            {
                return Err(err);
            }
        }
        Ok(())
    }
}
