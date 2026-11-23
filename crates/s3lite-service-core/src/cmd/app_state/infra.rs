//! Process-state context `infra`: Object layer slot, local drives, locks, grid, transports, operation timeouts, pool metrics.
#![warn(unused_must_use)]
use crate::cmd::hub_ports::PoolsHandle;
use crate::cmd::pools_types::{
    new_delete_operation_timeout, new_listing_operation_timeout, new_operation_timeout,
    new_shared_lock_timeout,
};
use s3lite_kernel::domain::kernel::dynamic_timeouts::DynamicTimeout;
use s3lite_locks::{LocalLocker, SharedLock};
use s3lite_metacache::cmd::{MetacacheManager, metacache};
use s3lite_metrics_types::netperf_rx::NetPerfRX;
use s3lite_ports::cmd::LocalDrives;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_state::Svc;
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::sync::LazyLock;
use parking_lot::RwLock as PLRwLock;
use crate::internal::grid;
use crate::internal::handlers;
use std::sync::Arc;
use tokio::sync::mpsc;

s3lite_state::state_struct! {
    /// Object layer slot, local drives, locks, grid, transports, operation timeouts, pool metrics.
    pub struct InfraState {

        /// Was `static staleUploadsCleanupIntervalChangedCh`.
        pub stale_uploads_cleanup_interval_changed_ch: LazyLock<(mpsc::Sender<()>, Arc<tokio::sync::Mutex<mpsc::Receiver<()>>>)> = LazyLock::new(|| {
    let (tx, rx) = mpsc::channel::<()>(1);
    (tx, Arc::new(tokio::sync::Mutex::new(rx)))
});
        /// The listing cache manager of this node, over the host that reads the process state (installed by `metacacheOf`).
        /// Was `static localMetacacheMgr` (of the metacache crate).
        pub metacache: Svc<MetacacheManager> = Svc::new();
        /// Was `static globalDeleteOperationTimeout`.
        pub delete_operation_timeout: LazyLock<Arc<DynamicTimeout>> = LazyLock::new(new_delete_operation_timeout);
        /// Listing recovery has its own failure history and a five-second caller budget.
        /// Was `static globalListingOperationTimeout`.
        pub listing_operation_timeout: LazyLock<Arc<DynamicTimeout>> = LazyLock::new(new_listing_operation_timeout);
        /// Was `static globalOperationTimeout`.
        pub operation_timeout: LazyLock<Arc<DynamicTimeout>> = LazyLock::new(new_operation_timeout);
        /// Was `static globalForwarder`.
        pub forwarder: Svc<handlers::Forwarder> = Svc::new();
        /// Contains NIC interface name used for internode communication
        /// Was `static globalInternodeInterface`.
        pub internode_interface: LazyLock<PLRwLock<String>> = LazyLock::new(|| PLRwLock::new(String::new()));
        /// Was `static globalInternodeInterfaceOnce`.
        pub internode_interface_once: std::sync::Once = std::sync::Once::new();
        /// Was `static globalInternodeTransport`.
        pub internode_transport: Svc<dyn crate::internal::http::RoundTripper> = Svc::new();
        /// Common lock for various subsystems performing the leader tasks
        /// Was `static globalLeaderLock`.
        pub leader_lock: Svc<SharedLock> = Svc::new();
        /// The drives local to this node: endpoint map, set matrix and the mutex that serialises their updates.
        /// Was `static globalLocalDrivesMap`, `static globalLocalDrivesMu` and `static globalLocalSetDrives`.
        pub drives: LazyLock<Arc<LocalDrives>> = LazyLock::new(|| Arc::new(LocalDrives::new()));
        /// Was `static globalNetPerfRX`.
        pub net_perf_rx: LazyLock<NetPerfRX> = LazyLock::new(Default::default);
        /// Was `static globalSiteNetPerfRX`.
        pub site_net_perf_rx: LazyLock<NetPerfRX> = LazyLock::new(Default::default);
        /// local lock servers
        /// Was `static globalLockServer`.
        pub lock_server: Svc<LocalLocker> = Svc::new();
        /// Global mutex of the HTTP server slot (`newHTTPServerFn`/`setHTTPServer`).
        /// Was `static globalObjLayerMutex`.
        pub obj_layer_mutex: parking_lot::RwLock<()> = parking_lot::RwLock::new(());
        /// The object layer: set once by the composition code ([`ObjectLayerParts::install`]), read lock free.
        /// Was `static globalObjectAPI`.
        pub objects: Svc<dyn ObjectLayer> = Svc::new();
        /// What the pool layer offers its consumers besides the object layer (installed together with it).
        pub pools: Svc<dyn PoolsHandle> = Svc::new();
        /// The host the local drives and the scanner reach the process state through (installed with the object layer).
        pub xl_host: Svc<dyn XlStorageHost> = Svc::new();
        /// Was `static sharedLockTimeout`.
        pub shared_lock_timeout: LazyLock<Arc<DynamicTimeout>> = LazyLock::new(new_shared_lock_timeout);
        /// globalGrid is the global grid manager.
        /// Was `static globalGrid`.
        pub grid: arc_swap::ArcSwapOption<grid::Manager> = arc_swap::ArcSwapOption::const_empty();
        /// globalGridStart is a channel that will block startup of grid connections until closed.
        /// Was `static globalGridStart`.
        pub grid_start: LazyLock<tokio_util::sync::CancellationToken> = LazyLock::new(tokio_util::sync::CancellationToken::new);
        /// globalLockGrid is the global lock grid manager.
        /// Was `static globalLockGrid`.
        pub lock_grid: arc_swap::ArcSwapOption<grid::Manager> = arc_swap::ArcSwapOption::const_empty();
        /// globalLockGridStart is a channel that will block startup of lock grid connections until closed.
        /// Was `static globalLockGridStart`.
        pub lock_grid_start: LazyLock<tokio_util::sync::CancellationToken> = LazyLock::new(tokio_util::sync::CancellationToken::new);
    }
}

impl InfraState {
    /// The object layer once the composition code has installed it (the old `newObjectLayerFn()`).
    pub fn object_layer(&self) -> Option<Arc<dyn ObjectLayer>> {
        self.objects.clone()
    }

    /// The listing cache manager of this node (installed while the state is wired, see `metacacheOf`); an unwired
    /// state answers with the typed `NotInitialized` panic like every empty service slot.
    pub fn metacache(&self) -> Arc<MetacacheManager> {
        self.metacache.svc_arc().unwrap_or_else(|e| std::panic::panic_any(e))
    }
}
