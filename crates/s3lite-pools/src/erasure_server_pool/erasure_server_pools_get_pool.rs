use crate::prelude::*;
use crate::*;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_rt::supervisor::spawn_supervised;
use s3lite_ctx::Ctx;
use crate::internal::logger;
use crate::domain::kernel::units;
use futures::future::join_all;
use crate::erasure_server_pool::erasure_server_pools::ErasureServerPools;
use crate::erasure_server_pool::pool_available_space::PoolAvailableSpace;
use crate::erasure_server_pool::server_pools_available_space::ServerPoolsAvailableSpace;

impl ErasureServerPools {
/// The system directory of this deployment.
    pub fn sys(&self) -> &SysDirs {
        &self.deps.sys
    }

/// Installs the administration of the pools (once, before `start`).
    pub fn install_engine(&self, engine: Arc<dyn PoolEngine>) {
        let _ = self.engine.set(engine);
    }

/// The installed administration.
    pub fn engine(&self) -> &Arc<dyn PoolEngine> {
        self.engine.get().expect("the pool administration is installed when the pools are built")
    }

// Rust-only helper: the reference passes the *erasureServerPools pointer around freely.
    pub fn arc(&self) -> Arc<ErasureServerPools> {
        self.self_ref.upgrade().expect("erasureServerPools dropped")
    }

pub fn single_pool(&self) -> bool {
        self.server_pools.len() == 1
    }
}

impl ErasureServerPools {
// The object layer over the pools that were opened.
    pub(super) fn assemble(server_pools: Vec<Arc<ErasureSets>>, deployment_id: [u8; 16], s3_peer: Arc<S3PeerSys>, deps: Arc<ObjectLayerDeps>) -> Arc<ErasureServerPools> {
        let pool_count = server_pools.len();
        let z = Arc::new_cyclic(|weak| ErasureServerPools {
            pool_meta_mutex: tokio::sync::RwLock::new(()),
            pool_meta: parking_lot::RwLock::new(PoolMeta::default()),
            rebal_mu: tokio::sync::RwLock::new(()),
            rebal_meta: parking_lot::RwLock::new(None),
            rebal_cancel: parking_lot::Mutex::new(None),
            deployment_id,
            distribution_algo: FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V3.to_string(),
            server_pools,
            decommission_cancelers: parking_lot::Mutex::new(vec![None; pool_count]),
            s3_peer,
            mp_cache: dashmap::DashMap::new(),
            deps,
            self_ref: weak.clone(),
            engine: std::sync::OnceLock::new(),
        });

        // Initialize the pool meta, but set it to not save.
        // When z.Init below has loaded the poolmeta will be initialized,
        // and allowed to save.
        *z.pool_meta.write() = new_pool_meta(&z, &PoolMeta::default());
        z.pool_meta.write().dont_save = true;
        z
    }

// Starts what runs on the object layer, and returns the leader lock.
    pub async fn start(self: &Arc<Self>, ctx: &Ctx, deps: &Arc<ObjectLayerDeps>) -> Arc<SharedLock> {
        let leader_lock = bootstrap_trace(&**deps, "newSharedLock", async {
            new_shared_lock(GLOBAL_CONTEXT.clone(), self.clone(), "leader.lock".to_string(), deps.shared_lock_timeout.clone())
        }).await;

        // Start self healing after the object initialization
        // so various tasks will be useful
        bootstrap_trace(&**deps, "initAutoHeal", async {
            self.engine().start_auto_heal().await;
        }).await;

        // initialize the object layer.
        // (the caller publishes the object layer and the leader lock, see ObjectLayerParts::install)
        self.initialize_with_retries(ctx).await;

        // initialize the incomplete uploads cache
        // z.mpCache = xsync.NewMapOf[string, MultipartInfo]() -- created with the struct above
        let (pools, ctx) = (self.clone(), ctx.clone());
        spawn_supervised("stale multipart cache cleanup", ctx.to_token(), move || {
            let (pools, ctx) = (pools.clone(), ctx.clone());
            async move { pools.cleanup_stale_mp_cache(&ctx).await }
        });
        leader_lock
    }

// Initializes all pools; a retriable failure is tried again, any other one ends the process.
    pub(super) async fn initialize_with_retries(&self, ctx: &Ctx) {
        let mut attempt = 1;
        loop {
            let initialized = bootstrap_trace(&*self.deps, &format!("poolMeta.Init: loading pool metadata, attempt: {attempt}"), async {
                self.initialize(ctx).await // Initializes all pools.
            }).await;
            let Err(err) = initialized else {
                return;
            };
            if !config_retriable_errors(Some(&err)) {
                logger::log_fatal(&err, "Unable to initialize backend", &[]);
            }
            let retry = Duration::from_secs_f64(self.deps.rng.next_f64() * 5.0);
            storage_log_if(ctx, Some(&anyhow!("Unable to initialize backend: {err}, retrying in {retry:?}")), &[]);
            tokio::time::sleep(retry).await;
            attempt += 1;
        }
    }

pub async fn cleanup_stale_mp_cache(&self, ctx: &Ctx) {
        let timer = tokio::time::sleep(self.deps.api_config.get_stale_uploads_cleanup_interval());
        tokio::pin!(timer);

        loop {
            tokio::select! {
                _ = ctx.cancelled() => {
                    return;
                }
                _ = &mut timer => {
                    // z.mpCache.Range(...)
                    self.mp_cache.retain(|_id, info| {
                        // z.mpCache.Delete(id) -- no need to notify to peers, each node will delete its own cache.
                        self.deps.clock.now().signed_duration_since(*info.initiated).to_std().unwrap_or_default() < self.deps.api_config.get_stale_uploads_expiry()
                    });

                    // Reset for the next interval
                    timer.as_mut().reset(tokio::time::Instant::now() + self.deps.api_config.get_stale_uploads_cleanup_interval());
                }
            }
        }
    }

pub fn new_ns_lock(&self, bucket: &str, objects: impl s3lite_types::reloc::locking::NsObjects) -> Arc<dyn RWLocker> {
        self.server_pools[0].new_ns_lock(bucket, objects)
    }

// Return the disks belonging to the poolIdx, and setIdx.
    pub fn get_disks(&self, pool_idx: usize, set_idx: usize) -> Result<Vec<Option<Arc<dyn StorageAPI>>>> {
        if pool_idx < self.server_pools.len() && set_idx < self.server_pools[pool_idx].sets.len() {
            return Ok(self.server_pools[pool_idx].sets[set_idx].get_disks());
        }
        Err(anyhow!("Matching pool {}, set {} not found", units::ordinal(pool_idx + 1), units::ordinal(set_idx + 1)))
    }

// Return the count of disks in each pool
    pub fn set_drive_counts(&self) -> Vec<i32> {
        self.server_pools.iter().map(|pool| pool.set_drive_count() as i32).collect()
    }
}

impl ErasureServerPools {
// getAvailablePoolIdx will return an index that can hold size bytes.
    // -1 is returned if no serverPools have available space for the size given.
    pub async fn get_available_pool_idx(&self, ctx: &Ctx, bucket: &str, object: &str, size: i64) -> i32 {
        let mut server_pools = self.get_server_pools_available_space(ctx, bucket, object, size).await;
        server_pools.filter_max_used(100 - (100.0 * DISK_RESERVE_FRACTION) as i32);
        let total = server_pools.total_available();
        if total == 0 {
            return -1;
        }
        // choose when we reach this many
        server_pools.pool_at(rand::random::<u64>() % total)
    }

// getServerPoolsAvailableSpace will return the available space of each pool after storing the content.
    // If there is not enough space the pool will return 0 bytes available.
    // The size of each will be multiplied by the number of sets.
    // Negative sizes are seen as 0 bytes.
    pub async fn get_server_pools_available_space(&self, _ctx: &Ctx, bucket: &str, object: &str, size: i64) -> ServerPoolsAvailableSpace {
        let storage_infos = self.pool_disk_infos(object).await;
        ServerPoolsAvailableSpace(storage_infos.iter().enumerate().map(|(index, infos)| self.pool_available_space(index, infos.as_ref(), bucket, size)).collect())
    }

// The drive infos of the set that the object hashes to, in each pool that takes new writes.
    pub(super) async fn pool_disk_infos(&self, object: &str) -> Vec<Option<Vec<Option<DiskInfo>>>> {
        let mut storage_infos: Vec<Option<Vec<Option<DiskInfo>>>> = vec![None; self.server_pools.len()];
        // Skip suspended pools or pools participating in rebalance for any new
        // I/O.
        let futs = (0..self.server_pools.len()).filter(|&index| !self.is_suspended(index) && !self.is_pool_rebalancing(index)).map(|index| {
            let pool = self.server_pools[index].clone();
            async move {
                // Get the set where it would be placed.
                (index, get_disk_infos(&pool.get_hashed_set(object).get_disks()).await)
            }
        });

        // Wait for the go routines.
        for (index, infos) in join_all(futs).await {
            storage_infos[index] = Some(infos);
        }
        storage_infos
    }

pub(super) fn pool_available_space(&self, index: usize, infos: Option<&Vec<Option<DiskInfo>>>, bucket: &str, size: i64) -> PoolAvailableSpace {
        let unavailable = PoolAvailableSpace { index, ..Default::default() };
        let Some(infos) = infos else {
            return unavailable;
        };
        if !self.sys().is_meta_bucket(bucket) && !matches!(has_space_for(self.deps.host, infos, size), Ok(true)) {
            return unavailable;
        }
        let mut available = 0u64;
        let mut max_used_pct = 0;
        for disk in infos.iter().flatten() {
            if disk.total == 0 {
                continue;
            }
            available += disk.total - disk.used;

            // set maxUsedPct to the value from the disk with the least space percentage.
            max_used_pct = max_used_pct.max((disk.used * 100 / disk.total) as i32);
        }

        // Since we are comparing pools that may have a different number of sets
        // we multiply by the number of sets in the pool.
        // This will compensate for differences in set sizes
        // when choosing destination pool.
        // Different set sizes are already compensated by less disks.
        PoolAvailableSpace { index, available: available * self.server_pools[index].set_count as u64, max_used_pct }
    }
}
