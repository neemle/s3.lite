//! `ObjectLayerDeps`: what the erasure object layer is built from, and `ObjectLayerParts`: what building it produces.
//!
//! The Go constructor `newErasureServerPools` published its result itself: it set the process object layer, the leader
//! lock, the shard buffer pool and the local drive map, so the order of those writes was part of the boot sequence and
//! nothing could build a second, independent object layer. Here the constructor reads its shared handles from an
//! explicit [`ObjectLayerDeps`] and hands back an [`ObjectLayerParts`]; the composition code ([`ObjectLayerParts::install`])
//! is the only place that publishes them.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::internal::bpool;
use crate::internal::grid;
use s3lite_types::reloc::misc::blockSizeV2;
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
    pub operation_timeout: Arc<dynamicTimeout>,
    /// Lock acquisition timeout of delete operations (`globalDeleteOperationTimeout`).
    pub delete_operation_timeout: Arc<dynamicTimeout>,
    /// Lock acquisition timeout of the listing recovery (`globalListingOperationTimeout`).
    pub listing_operation_timeout: Arc<dynamicTimeout>,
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
    pub lock_server: &'static Svc<localLocker>,
    /// The grid manager of the internode transport (`globalGrid`), empty until `initGlobalGrid` ran.
    pub grid: &'static arc_swap::ArcSwapOption<grid::Manager>,
    /// Lock acquisition timeout of the leader lock (`sharedLockTimeout`).
    pub shared_lock_timeout: Arc<dynamicTimeout>,
    /// What the local drives and the OS helpers of the engine read from the server (`XlStorageHost`).
    pub xl: Arc<dyn XlStorageHost>,
    /// The listing cache manager of this node, with the host its caches read from (`localMetacacheMgr`).
    pub metacache: Arc<metacacheManager>,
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
pub struct RootEngineHost {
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
        self.app.cfg.drive_config.read().GetMaxTimeout()
    }

    fn sys_dirs(&self) -> SysDirs {
        self.app.rt.sys_dirs()
    }

    fn rename_all(&self, src: &str, dst: &str, base_dir: &str) -> Result<()> {
        renameAll(&*self.xl, src, dst, base_dir)
    }

    async fn save_healing_tracker(&self, ctx: &Ctx, tracker: &mut healingTracker) -> Result<()> {
        tracker.save(self.app, ctx).await
    }

    fn new_storage_api(&self, endpoint: Endpoint, opts: storageOpts) -> Result<Arc<dyn StorageAPI>> {
        newStorageAPIImpl(endpoint, opts, StorageHosts { rpc: self.rpc.clone(), xl: self.xl.clone(), grid: &self.app.infra.grid, sys: self.app.rt.sys_dirs() })
    }
}

/// The default of `globalOperationTimeout`.
pub fn newOperationTimeout() -> Arc<dynamicTimeout> {
    newDynamicTimeout(Duration::from_secs(10 * 60), Duration::from_secs(5 * 60))
}

/// The default of `globalDeleteOperationTimeout`.
pub fn newDeleteOperationTimeout() -> Arc<dynamicTimeout> {
    newDynamicTimeout(Duration::from_secs(5 * 60), Duration::from_secs(60))
}

/// The default of `sharedLockTimeout`.
pub fn newSharedLockTimeout() -> Arc<dynamicTimeout> {
    newDynamicTimeoutWithOpts(dynamicTimeoutOpts {
        timeout: Duration::from_secs(30),
        minimum: Duration::from_secs(10),
        retryInterval: Duration::from_secs(60),
    })
}

/// The default of `globalListingOperationTimeout`: its own failure history and a five-second caller budget.
pub fn newListingOperationTimeout() -> Arc<dynamicTimeout> {
    newDynamicTimeout(Duration::from_secs(5), Duration::from_secs(5))
}

/// The number of shard buffers a node keeps: single node 1024, distributed 2048, at most a quarter of the memory
/// (half a block per buffer pair), 256 on CI and 32 bit platforms.
pub fn shardBufferCount(dist: bool, cicd: bool, available_memory: u64) -> u64 {
    let n = if dist { 2048u64 } else { 1024u64 };
    let n = n.min(available_memory / (blockSizeV2 as u64 * 2));
    if cicd || usize::BITS == 32 { 256 } else { n }
}

/// Builds the shard buffer pool of `n` buffers (pre-populated from 16384 buffers, which is 32 GiB of 2 MiB blocks).
pub fn newShardBufferPool(n: u64) -> Arc<bpool::BytePoolCap> {
    let pool = bpool::NewBytePoolCap(n, blockSizeV2 as isize, blockSizeV2 as isize * 2);
    if n >= 16384 {
        pool.Populate();
    }
    Arc::new(pool)
}

/// The shard buffer pool sized for the node described by `rt` (distributed mode, CI flag, available memory).
fn shardBufferPoolFor(rt: &RuntimeState) -> Arc<bpool::BytePoolCap> {
    let n = shardBufferCount(
        rt.is_dist_erasure.load(std::sync::atomic::Ordering::SeqCst),
        rt.is_cicd.load(std::sync::atomic::Ordering::SeqCst),
        availableMemory(),
    );
    newShardBufferPool(n)
}

/// A runtime state of its own (leaked: a test layer lives as long as the process) over the given system directory name.
fn leakedRuntime(sys: &SysDirs) -> &'static RuntimeState {
    let rt: &'static RuntimeState = Box::leak(Box::new(RuntimeState::new()));
    rt.set_sys_dirs(sys.clone()).ok();
    rt
}

impl ObjectLayerDeps {

    /// The dependencies of the running server: the handles of the given state, with the shard buffer pool sized
    /// for this node (the coders of the object layer take it with `Erasure::with_pool`).
    pub fn from_state(app: &'static AppState) -> Arc<Self> {
        let byte_pool = shardBufferPoolFor(&app.rt);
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
            metacache: metacacheOf(app),
            rt: &app.rt, cfg: &app.cfg, tele: &app.tele, life: &app.life, infra: &app.infra,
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
    pub fn standalone_with(sys: SysDirs) -> Arc<Self> {
        let a = app();
        let rt = leakedRuntime(&sys);
        Arc::new(Self {
            drives: Arc::new(LocalDrives::new()),
            operation_timeout: newOperationTimeout(),
            delete_operation_timeout: newDeleteOperationTimeout(),
            listing_operation_timeout: newListingOperationTimeout(),
            byte_pool: newShardBufferPool(256),
            engine: Arc::new(DefaultEngineHost),
            rpc: Arc::new(DefaultRpcClientHost),
            // Own heal and scanner state (leaked: a test layer lives as long as the process).
            heal: Box::leak(Box::new(HealState::new())),
            scanner: Box::leak(Box::new(ScannerState::new())),
            lock_server: Box::leak(Box::new(Svc::new())),
            grid: Box::leak(Box::new(arc_swap::ArcSwapOption::const_empty())),
            shared_lock_timeout: newSharedLockTimeout(),
            xl: Arc::new(DefaultXlStorageHost::new()),
            metacache: metacacheManager::new(Arc::new(DefaultMetacacheHost)),
            // The bucket, lifecycle, notification, tier and replication systems stay the process ones.
            buckets: &a.buckets, ilm: &a.ilm, notify: &a.notify, tiers: &a.tiers, repl: &a.repl,
            // Own state, like the heal and scanner handles above (every field starts at its initial value).
            rt,
            cfg: Box::leak(Box::new(ConfigState::new())),
            tele: Box::leak(Box::new(TeleState::new())),
            life: Box::leak(Box::new(LifeState::new())),
            infra: Box::leak(Box::new(InfraState::new())),
            sys,
            app: a,
        })
    }
}

/// What `newErasureServerPools` produces, for the composition code to publish.
pub struct ObjectLayerParts {
    /// The object layer.
    pub objects: Arc<erasureServerPools>,
    /// The cluster-wide leader lock (`leader.lock`), which runs on `objects`.
    pub leader_lock: Arc<sharedLock>,
}

impl ObjectLayerParts {
    /// Publishes the parts in the process state: the leader lock first, then the object layer (so that a reader that
    /// sees the object layer finds the leader lock), and returns the object layer.
    pub fn install(self, app: &AppState) -> Arc<dyn ObjectLayer> {
        *app.infra.leader_lock.write() = Some(self.leader_lock);
        let objects: Arc<dyn ObjectLayer> = self.objects;
        *app.infra.objects.write() = Some(objects.clone());
        objects
    }
}
