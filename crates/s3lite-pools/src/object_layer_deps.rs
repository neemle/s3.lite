//! `ObjectLayerDeps`: what the erasure object layer is built from, and `ObjectLayerParts`: what building it produces.
//!
//! The Go constructor `newErasureServerPools` published its result itself: it set the process object layer, the leader
//! lock, the shard buffer pool and the local drive map, so the order of those writes was part of the boot sequence and
//! nothing could build a second, independent object layer. Here the constructor reads its shared handles from an
//! explicit [`ObjectLayerDeps`] and hands back an [`ObjectLayerParts`]; the composition code ([`ObjectLayerParts::install`])
//! is the only place that publishes them.
#![warn(unused_must_use)]
use crate::cmd::available_memory;
use super::*;
use crate::internal::bpool;
use crate::internal::grid;
use s3lite_types::reloc::misc::BLOCK_SIZE_V2;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_erasure::env::{DefaultEngineHost, EngineHost};
use s3lite_rpc_client::{DefaultRpcClientHost, RpcClientHost};
use s3lite_metacache::DefaultMetacacheHost;
use s3lite_xl_storage::host::{DefaultXlStorageHost, XlStorageHost};
use std::time::Duration;

/// The shared handles of one object layer. Cloning shares them (every field is an `Arc`).
#[derive(Clone)]
pub struct ObjectLayerDeps {
    /// The drives local to this node (`globalLocalDrivesMap` and friends).
    pub drives: Arc<LocalDrives>,
    /// Lock acquisition timeout of the namespace locks of object operations (`globalOperationTimeout`).
    pub operation_timeout: Arc<DynamicTimeout>,
    /// Lock acquisition timeout of delete operations (`globalDeleteOperationTimeout`).
    pub delete_operation_timeout: Arc<DynamicTimeout>,
    /// Lock acquisition timeout of the listing recovery (`globalListingOperationTimeout`).
    pub listing_operation_timeout: Arc<DynamicTimeout>,
    /// The shard buffer pool (`globalBytePoolCap`).
    pub byte_pool: Arc<bpool::BytePoolCap>,
    /// What the erasure engine needs from its host: the drive timeout, the drive factory, the renamer and the healing
    /// tracker store (`s3lite_erasure::env::EngineHost`).
    pub engine: Arc<dyn EngineHost>,
    /// What the inter-node clients (remote drives, lock clients) need from their host (`RpcClientHost`).
    pub rpc: Arc<dyn RpcClientHost>,
    /// The heal state the engine queues partial operations on and heals through (MRF, background heal state).
    pub heal: &'static HealState,
    /// The scanner state the engine reads (cleanup sleepers, scan slots, metrics).
    pub scanner: &'static ScannerState,
    /// The local lock server of this node (`globalLockServer`), empty until the lock REST handlers are registered.
    pub lock_server: &'static Svc<LocalLocker>,
    /// The grid manager of the internode transport (`globalGrid`), empty until `initGlobalGrid` ran.
    pub grid: &'static arc_swap::ArcSwapOption<grid::Manager>,
    /// Lock acquisition timeout of the leader lock (`sharedLockTimeout`).
    pub shared_lock_timeout: Arc<DynamicTimeout>,
    /// What the local drives and the OS helpers of the engine read from the server (`XlStorageHost`).
    pub xl: Arc<dyn XlStorageHost>,
    /// The listing cache manager of this node, with the host its caches read from (`localMetacacheMgr`).
    pub metacache: Arc<MetacacheManager>,
    /// The bucket metadata and per-bucket configuration systems the engine reads (versioning, object lock, lifecycle).
    pub buckets: &'static BucketsState,
    /// The lifecycle state (lifecycle system, expiry and transition queues).
    pub ilm: &'static IlmState,
    /// The notification state (peer fan-out, event notifier).
    pub notify: &'static NotifyState,
    /// The tier configuration the engine transitions to and reads from.
    pub tiers: &'static TiersState,
    /// The replication state (bucket targets).
    pub repl: &'static ReplState,
    /// Topology and mode flags of the node (endpoints, node name, distributed / erasure switches).
    pub rt: &'static RuntimeState,
    /// The reloadable configuration the engine reads (storage class, api, drive config).
    pub cfg: &'static ConfigState,
    /// The API configuration as a snapshot that every reload replaces (no read of the process state).
    pub api_config: s3lite_ports::hubs::runtime::ConfigView<ApiConfigFields>,
    /// The clock and the randomness of the engine (the system's unless a test hands another).
    pub clock: Arc<dyn s3lite_ports::hubs::runtime::Clock>,
    pub rng: Arc<dyn s3lite_ports::hubs::runtime::Rng>,
    /// The trace bus and the counters the engine publishes to.
    pub tele: &'static TeleState,
    /// The lifecycle flags the engine reads (drive monitoring).
    pub life: &'static LifeState,
    /// The process-wide infrastructure slots the engine reads beyond the handles above (stale-upload cleanup channel,
    /// the pool test hooks).
    pub infra: &'static InfraState,
    /// The system directory of this deployment and the volume names derived from it.
    pub sys: SysDirs,
    /// The state these handles were taken from, for the engine paths that act through several contexts at once (the
    /// lifecycle expiry applies, the events).
    pub app: &'static AppState,
}

/// The engine host of the running server: reads the live drive config and calls the storage adapters and the heal
/// service (the engine cannot link them).
pub(crate) struct RootEngineHost {
    app: &'static AppState,
    rpc: Arc<dyn RpcClientHost>,
    xl: Arc<dyn XlStorageHost>,
}

impl RootEngineHost {
    /// The host over a process state.
    pub fn of(app: &'static AppState) -> Self {
        Self { app, rpc: Arc::new(RootRpcClientHost::new(app)), xl: Arc::new(RootXlStorageHost::of(app)) }
    }


}

#[async_trait::async_trait]
impl EngineHost for RootEngineHost {
    fn drive_max_timeout(&self) -> Duration {
        self.app.cfg.drive_config.read().get_max_timeout()
    }

    fn sys_dirs(&self) -> SysDirs {
        self.app.rt.sys_dirs()
    }

    fn rename_all(&self, source: &str, destination: &str, base_dir: &str) -> Result<()> {
        rename_all(&*self.xl, source, destination, base_dir)
    }

    async fn save_healing_tracker(&self, ctx: &Ctx, tracker: &mut HealingTracker) -> Result<()> {
        tracker.save(self.app, ctx).await
    }

    fn new_storage_api(&self, endpoint: Endpoint, options: StorageOpts) -> Result<Arc<dyn StorageAPI>> {
        new_storage_api_impl(endpoint, options, StorageHosts { rpc: self.rpc.clone(), xl: self.xl.clone(), grid: &self.app.infra.grid, sys: self.app.rt.sys_dirs() })
    }
}

/// The number of shard buffers a node keeps: single node 1024, distributed 2048, at most a quarter of the memory
/// (half a block per buffer pair), 256 on CI and 32 bit platforms.
pub fn shard_buffer_count(dist: bool, cicd: bool, available_memory: u64) -> u64 {
    let n = if dist { 2048u64 } else { 1024u64 };
    let n = n.min(available_memory / (BLOCK_SIZE_V2 as u64 * 2));
    if cicd || usize::BITS == 32 { 256 } else { n }
}

/// Builds the shard buffer pool of `n` buffers (pre-populated from 16384 buffers, which is 32 GiB of 2 MiB blocks).
pub(crate) fn new_shard_buffer_pool(n: u64) -> Arc<bpool::BytePoolCap> {
    let pool = bpool::new_byte_pool_cap(n, BLOCK_SIZE_V2 as isize, BLOCK_SIZE_V2 as isize * 2);
    if n >= 16384 {
        pool.populate();
    }
    Arc::new(pool)
}

/// The shard buffer pool sized for the node described by `rt` (distributed mode, CI flag, available memory).
fn shard_buffer_pool_for(runtime: &RuntimeState) -> Arc<bpool::BytePoolCap> {
    let n = shard_buffer_count(
        runtime.is_dist_erasure.load(std::sync::atomic::Ordering::SeqCst),
        runtime.is_cicd.load(std::sync::atomic::Ordering::SeqCst),
        available_memory(),
    );
    new_shard_buffer_pool(n)
}

impl ObjectLayerDeps {

    /// The dependencies of the running server: the handles of the given state, with the shard buffer pool sized
    /// for this node (the coders of the object layer take it with `Erasure::with_pool`).
    pub fn from_state(app: &'static AppState) -> Arc<Self> {
        let byte_pool = shard_buffer_pool_for(&app.rt);
        Arc::new(Self {
            drives: app.infra.drives.clone(),
            operation_timeout: app.infra.operation_timeout.clone(),
            delete_operation_timeout: app.infra.delete_operation_timeout.clone(),
            listing_operation_timeout: app.infra.listing_operation_timeout.clone(),
            byte_pool,
            engine: Arc::new(RootEngineHost::of(app)),
            rpc: Arc::new(RootRpcClientHost::new(app)),
            heal: &app.heal,
            scanner: &app.scanner,
            lock_server: &app.infra.lock_server,
            grid: &app.infra.grid,
            shared_lock_timeout: app.infra.shared_lock_timeout.clone(),
            xl: Arc::new(RootXlStorageHost::of(app)),
            metacache: metacache_of(app),
            rt: &app.rt, cfg: &app.cfg, api_config: app.cfg.api_config.view(), clock: Arc::new(s3lite_ports::hubs::runtime::SystemClock), rng: Arc::new(ThreadRng), tele: &app.tele, life: &app.life, infra: &app.infra,
            buckets: &app.buckets, ilm: &app.ilm, notify: &app.notify, tiers: &app.tiers, repl: &app.repl,
            sys: app.rt.sys_dirs(),
            app,
        })
    }

    /// Independent dependencies that share nothing with the process state: own drive registry, own timeouts and a
    /// small pool.
    pub fn standalone() -> Arc<Self> {
        Self::standalone_with(SysDirs::standard())
    }

    /// [`ObjectLayerDeps::standalone`] over the given system directory name.
    pub fn standalone_with(sys_dirs: SysDirs) -> Arc<Self> {
        // A state of its own (leaked: a test layer lives as long as the process); the hosts, timeouts and pool are the
        // library defaults instead of the ones of a running node.
        let a: &'static AppState = Box::leak(Box::new(AppState::new()));
        let _ = a.rt.set_sys_dirs(sys_dirs.clone());
        Arc::new(Self {
            drives: Arc::new(LocalDrives::new()),
            operation_timeout: new_operation_timeout(),
            delete_operation_timeout: new_delete_operation_timeout(),
            listing_operation_timeout: new_listing_operation_timeout(),
            byte_pool: new_shard_buffer_pool(256),
            engine: Arc::new(DefaultEngineHost),
            rpc: Arc::new(DefaultRpcClientHost),
            heal: &a.heal,
            scanner: &a.scanner,
            lock_server: &a.infra.lock_server,
            grid: &a.infra.grid,
            shared_lock_timeout: new_shared_lock_timeout(),
            xl: Arc::new(DefaultXlStorageHost::new()),
            metacache: MetacacheManager::new(Arc::new(DefaultMetacacheHost)),
            rt: &a.rt, cfg: &a.cfg, api_config: a.cfg.api_config.view(), clock: Arc::new(s3lite_ports::hubs::runtime::SystemClock), rng: Arc::new(ThreadRng), tele: &a.tele, life: &a.life, infra: &a.infra,
            buckets: &a.buckets, ilm: &a.ilm, notify: &a.notify, tiers: &a.tiers, repl: &a.repl,
            sys: sys_dirs,
            app: a,
        })
    }
}

/// What `newErasureServerPools` produces, for the composition code to publish.
pub struct ObjectLayerParts {
    /// The object layer.
    pub objects: Arc<ErasureServerPools>,
    /// The cluster-wide leader lock (`leader.lock`), which runs on `objects`.
    pub leader_lock: Arc<SharedLock>,
}

impl ObjectLayerParts {
    /// Publishes the parts in the process state: the leader lock first, then the object layer (so that a reader that
    /// sees the object layer finds the leader lock), and returns the object layer.
    pub fn install(self, app: &'static AppState) -> Arc<dyn ObjectLayer> {
        // the heal queue and the batch metrics are what the object layer reports to (idempotent: a state that has them keeps them)
        install_heal(app);
        install_batch(app);
        *app.infra.leader_lock.write() = Some(self.leader_lock);
        let pools: Arc<dyn PoolsHandle> = self.objects.clone();
        *app.infra.pools.write() = Some(pools);
        *app.infra.xl_host.write() = Some(Arc::new(RootXlStorageHost::of(app)));
        let objects: Arc<dyn ObjectLayer> = self.objects;
        *app.infra.objects.write() = Some(objects.clone());
        objects
    }
}

impl<'a> From<&'a ObjectLayerDeps> for BootTrace<'a> {
    fn from(deps: &'a ObjectLayerDeps) -> Self {
        Self { tele: deps.tele, rt: deps.rt }
    }
}
