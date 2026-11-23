//! `ObjectLayerDeps`: what the erasure object layer is built from, and `ObjectLayerParts`: what building it produces.
//!
//! The Go constructor `newErasureServerPools` published its result itself: it set the process object layer, the leader
//! lock, the shard buffer pool and the local drive map, so the order of those writes was part of the boot sequence and
//! nothing could build a second, independent object layer. Here the constructor reads its shared handles from an
//! explicit [`ObjectLayerDeps`] and hands back an [`ObjectLayerParts`]; the composition code ([`ObjectLayerParts::install`])
//! is the only place that publishes them.
#![warn(unused_must_use)]
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use s3lite_metacache::cmd::MetacacheManager;
use s3lite_ports::cmd::LocalDrives;
use s3lite_service_core::cmd::{AppState, BootTrace, BucketObjectLockQueries, LocalLocker, Svc, available_memory};
use s3lite_service_core::cmd::hub_ports::{ApiConfigFields, HostPorts, ThreadRng};
use s3lite_service_core::cmd::pools_types::{
    new_delete_operation_timeout, new_listing_operation_timeout, new_operation_timeout,
    new_shared_lock_timeout,
};
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use crate::internal::bpool;
use crate::internal::grid;
use s3lite_types::reloc::misc::BLOCK_SIZE_V2;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use std::sync::Arc;
use s3lite_erasure::env::{DefaultEngineHost, EngineHost};
use s3lite_rpc_client::{DefaultRpcClientHost, RpcClientHost};
use s3lite_metacache::DefaultMetacacheHost;
use s3lite_xl_storage::host::{DefaultXlStorageHost, XlStorageHost};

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
    pub host: HostPorts<'static>,
    /// The process facts of the node the engine reads (name, deployment id, mode, endpoints), as the narrow ports.
    pub node: &'static dyn s3lite_ports::hubs::node::NodeFacts,
    /// Where the engine records the deployment id it reads from the format of the drives.
    pub deployment: &'static dyn s3lite_ports::hubs::node::DeploymentRecorder,
    /// The storage class (parity of the standard and the reduced redundancy class, inline blocks) as a snapshot that every reload replaces.
    pub storage_class: s3lite_ports::hubs::runtime::ConfigView<crate::internal::config::storageclass::Config>,
    /// The drive configuration (the drive timeout) as a snapshot that every reload replaces.
    pub drive_config: s3lite_ports::hubs::runtime::ConfigView<crate::internal::config::drive::Config>,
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

/// The number of shard buffers a node keeps: single node 1024, distributed 2048, at most a quarter of the memory
/// (half a block per buffer pair), 256 on CI and 32 bit platforms.
pub fn shard_buffer_count(dist: bool, cicd: bool, available_memory: u64) -> u64 {
    let n = if dist { 2048u64 } else { 1024u64 };
    let n = n.min(available_memory / (BLOCK_SIZE_V2 as u64 * 2));
    if cicd || usize::BITS == 32 { 256 } else { n }
}

/// Builds the shard buffer pool of `n` buffers (pre-populated from 16384 buffers, which is 32 GiB of 2 MiB blocks).
pub fn new_shard_buffer_pool(n: u64) -> Arc<bpool::BytePoolCap> {
    let pool = bpool::new_byte_pool_cap(n, BLOCK_SIZE_V2 as isize, BLOCK_SIZE_V2 as isize * 2);
    if n >= 16384 {
        pool.populate();
    }
    Arc::new(pool)
}

impl ObjectLayerDeps {
    /// The default object lock rules of the buckets, as the overwrite checks of the write paths ask for them.
    pub fn object_lock(&self) -> &dyn BucketObjectLockQueries {
        &self.buckets.bucket_object_lock_sys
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
        let _ = a.cells.rt.set_sys_dirs(sys_dirs.clone());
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
            host: a.host_ports(), node: a.host_ports().node, deployment: &a.cells.rt, storage_class: a.host_ports().storage_class.clone(), drive_config: a.host_ports().drive_config.clone(), api_config: a.host_ports().api.clone(), clock: Arc::new(s3lite_ports::hubs::runtime::SystemClock), rng: Arc::new(ThreadRng), tele: &a.tele, life: &a.life, infra: &a.infra,
            buckets: &a.buckets, ilm: &a.ilm, notify: &a.notify, tiers: &a.tiers, repl: &a.repl,
            sys: sys_dirs,
            app: a,
        })
    }
}

impl<'a> From<&'a ObjectLayerDeps> for BootTrace<'a> {
    fn from(deps: &'a ObjectLayerDeps) -> Self {
        Self { tele: deps.tele, rt: deps.host }
    }
}
