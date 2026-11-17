//! AppState context `infra`: Object layer slot, local drives, locks, grid, transports, operation timeouts, pool metrics.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use std::sync::LazyLock;
use std::sync::atomic::AtomicI32;
use crate::s3_client::pkg::set;
use parking_lot::RwLock as PLRwLock;
use std::sync::atomic::AtomicI64;
use crate::internal::grid;
use crate::internal::handlers;
use crate::internal::config::drive;
use crate::vendor::net_http as http;
use parking_lot::Mutex;
use parking_lot::RwLock;
use s3lite_rpc_proto::cmd::peer_s3_common::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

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
        pub metacache: Svc<metacacheManager> = Svc::new();
        /// Was `static globalDeleteOperationTimeout`.
        pub delete_operation_timeout: LazyLock<Arc<dynamicTimeout>> = LazyLock::new(newDeleteOperationTimeout);
        /// Listing recovery has its own failure history and a five-second caller budget.
        /// Was `static globalListingOperationTimeout`.
        pub listing_operation_timeout: LazyLock<Arc<dynamicTimeout>> = LazyLock::new(newListingOperationTimeout);
        /// Was `static globalOperationTimeout`.
        pub operation_timeout: LazyLock<Arc<dynamicTimeout>> = LazyLock::new(newOperationTimeout);
        /// Was `static globalForwarder`.
        pub forwarder: Svc<handlers::Forwarder> = Svc::new();
        /// Contains NIC interface name used for internode communication
        /// Was `static globalInternodeInterface`.
        pub internode_interface: LazyLock<PLRwLock<String>> = LazyLock::new(|| PLRwLock::new(String::new()));
        /// Was `static globalInternodeInterfaceOnce`.
        pub internode_interface_once: std::sync::Once = std::sync::Once::new();
        /// Was `static globalInternodeTransport`.
        pub internode_transport: Svc<dyn crate::internal::http::RoundTripper> = Svc::new();
        /// Set last client perf extra time (get lock, and validate)
        /// Was `static globalLastClientPerfExtraTime`.
        pub last_client_perf_extra_time: AtomicI64 = AtomicI64::new(0);
        /// Common lock for various subsystems performing the leader tasks
        /// Was `static globalLeaderLock`.
        pub leader_lock: Svc<sharedLock> = Svc::new();
        /// The drives local to this node: endpoint map, set matrix and the mutex that serialises their updates.
        /// Was `static globalLocalDrivesMap`, `static globalLocalDrivesMu` and `static globalLocalSetDrives`.
        pub drives: LazyLock<Arc<LocalDrives>> = LazyLock::new(|| Arc::new(LocalDrives::new()));
        /// Was `static globalNetPerfRX`.
        pub net_perf_rx: LazyLock<netPerfRX> = LazyLock::new(Default::default);
        /// Was `static globalSiteNetPerfRX`.
        pub site_net_perf_rx: LazyLock<netPerfRX> = LazyLock::new(Default::default);
        /// local lock servers
        /// Was `static globalLockServer`.
        pub lock_server: Svc<localLocker> = Svc::new();
        /// Global mutex of the HTTP server slot (`newHTTPServerFn`/`setHTTPServer`).
        /// Was `static globalObjLayerMutex`.
        pub obj_layer_mutex: parking_lot::RwLock<()> = parking_lot::RwLock::new(());
        /// The object layer: set once by the composition code ([`ObjectLayerParts::install`]), read lock free.
        /// Was `static globalObjectAPI`.
        pub objects: Svc<dyn ObjectLayer> = Svc::new();
        /// Was `static sharedLockTimeout`.
        pub shared_lock_timeout: LazyLock<Arc<dynamicTimeout>> = LazyLock::new(newSharedLockTimeout);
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
    /// The listing cache manager of this node (installed while the state is wired, see `metacacheOf`); an unwired
    /// state answers with the typed `NotInitialized` panic like every empty service slot.
    pub fn metacache(&self) -> Arc<metacacheManager> {
        self.metacache.svc_arc().unwrap_or_else(|e| std::panic::panic_any(e))
    }
}
