//! AppState context `infra`: Object layer slot, local drives, locks, grid, transports, operation timeouts, pool metrics.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use once_cell::sync::Lazy;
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
use std::sync::LazyLock;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

s3lite_state::state_struct! {
    /// Object layer slot, local drives, locks, grid, transports, operation timeouts, pool metrics.
    pub struct InfraState {
        /// Was `static globalDecommissionMetrics`.
        pub decommission_metrics: decomMetrics = decomMetrics {};
        /// deleteAllBeforePlacement, when a test sets it, runs after a purge approved
        /// the versions of a key and before it reads their placement, with the bucket
        /// and the encoded key: a write that reaches the key then, as one that
        /// bypasses the object lock would, must refuse the purge.
        /// Was `static deleteAllBeforePlacement`.
        pub delete_all_before_placement: parking_lot::RwLock<Option<Box<dyn Fn(&str, &str) + Send + Sync>>> = parking_lot::const_rwlock(None);
        /// migrationHistoryLoaded, when a test sets it, is told each time a migration
        /// walk reads the history of a key.
        /// Was `static migrationHistoryLoaded`.
        pub migration_history_loaded: parking_lot::RwLock<Option<Box<dyn Fn(&str) + Send + Sync>>> = parking_lot::const_rwlock(None);
        /// Was `static deleteSetGroupsLimit`.
        pub delete_set_groups_limit: AtomicI32 = AtomicI32::new(0);
        /// getNSLocksEvent, when a test sets it, is told when getNSLocks gives up a
        /// bounded wait ("bounded-timeout"), starts to wait for that lock alone
        /// ("idle-wait") and got it ("idle-acquired"), with the index of the lock.
        /// Was `static getNSLocksEvent`.
        pub get_ns_locks_event: Lazy<arc_swap::ArcSwapOption<Box<dyn Fn(&str, usize) + Send + Sync>>> = Lazy::new(|| arc_swap::ArcSwapOption::empty());
        /// Was `static globalRebalanceMetrics`.
        pub rebalance_metrics: rebalanceMetrics = rebalanceMetrics {};
        /// Was `static staleUploadsCleanupIntervalChangedCh`.
        pub stale_uploads_cleanup_interval_changed_ch: Lazy<(mpsc::Sender<()>, Arc<tokio::sync::Mutex<mpsc::Receiver<()>>>)> = Lazy::new(|| {
    let (tx, rx) = mpsc::channel::<()>(1);
    (tx, Arc::new(tokio::sync::Mutex::new(rx)))
});
        /// Was `static globalDeleteOperationTimeout`.
        pub delete_operation_timeout: Lazy<Arc<dynamicTimeout>> = Lazy::new(|| newDynamicTimeout(Duration::from_secs(5 * 60), Duration::from_secs(1 * 60)));
        /// Listing recovery has its own failure history and a five-second caller budget.
        /// Was `static globalListingOperationTimeout`.
        pub listing_operation_timeout: Lazy<Arc<dynamicTimeout>> = Lazy::new(|| newDynamicTimeout(Duration::from_secs(5), Duration::from_secs(5)));
        /// Was `static globalOperationTimeout`.
        pub operation_timeout: Lazy<Arc<dynamicTimeout>> = Lazy::new(|| newDynamicTimeout(Duration::from_secs(10 * 60), Duration::from_secs(5 * 60)));
        /// Was `static globalForwarder`.
        pub forwarder: Svc<handlers::Forwarder> = Svc::new();
        /// Contains NIC interface name used for internode communication
        /// Was `static globalInternodeInterface`.
        pub internode_interface: Lazy<PLRwLock<String>> = Lazy::new(|| PLRwLock::new(String::new()));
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
        /// Map of local drives to this node, this is set during server startup,
        /// disk reconnect and mutated by HealFormat. Hold globalLocalDrivesMu to access.
        /// Was `static globalLocalDrivesMap`.
        pub local_drives_map: Lazy<PLRwLock<HashMap<String, Arc<dyn StorageAPI>>>> = Lazy::new(|| PLRwLock::new(HashMap::new()));
        /// Was `static globalLocalDrivesMu`.
        pub local_drives_mu: PLRwLock<()> = PLRwLock::new(());
        /// Was `static globalNetPerfRX`.
        pub net_perf_rx: Lazy<netPerfRX> = Lazy::new(|| Default::default());
        /// Was `static globalSiteNetPerfRX`.
        pub site_net_perf_rx: Lazy<netPerfRX> = Lazy::new(|| Default::default());
        /// local lock servers
        /// Was `static globalLockServer`.
        pub lock_server: Svc<localLocker> = Svc::new();
        /// Global object layer mutex, used for safely updating object layer.
        /// Was `static globalObjLayerMutex`.
        pub obj_layer_mutex: parking_lot::RwLock<()> = parking_lot::RwLock::new(());
        /// Global object layer, only accessed by globalObjectAPI.
        /// Was `static globalObjectAPI`.
        pub object_api: once_cell::sync::Lazy<parking_lot::RwLock<Option<Arc<dyn ObjectLayer>>>> = once_cell::sync::Lazy::new(|| parking_lot::RwLock::new(None));
        /// Was `static sharedLockTimeout`.
        pub shared_lock_timeout: Lazy<Arc<dynamicTimeout>> = Lazy::new(|| newDynamicTimeoutWithOpts(dynamicTimeoutOpts {
    timeout: Duration::from_secs(30),
    minimum: Duration::from_secs(10),
    retryInterval: Duration::from_secs(60),
}));
        /// globalGrid is the global grid manager.
        /// Was `static globalGrid`.
        pub grid: arc_swap::ArcSwapOption<grid::Manager> = arc_swap::ArcSwapOption::const_empty();
        /// globalGridStart is a channel that will block startup of grid connections until closed.
        /// Was `static globalGridStart`.
        pub grid_start: Lazy<tokio_util::sync::CancellationToken> = Lazy::new(|| tokio_util::sync::CancellationToken::new());
        /// globalLocalSetDrives is used for local drive as well as remote REST
        /// API caller for other nodes to talk to this node.
        ///
        /// Any updates to this must be serialized via globalLocalDrivesMu (locker)
        /// Was `static globalLocalSetDrives`.
        pub local_set_drives: LazyLock<RwLock<Vec<Vec<Vec<Option<Arc<dyn StorageAPI>>>>>>> = LazyLock::new(|| RwLock::new(Vec::new()));
        /// globalLockGrid is the global lock grid manager.
        /// Was `static globalLockGrid`.
        pub lock_grid: arc_swap::ArcSwapOption<grid::Manager> = arc_swap::ArcSwapOption::const_empty();
        /// globalLockGridStart is a channel that will block startup of lock grid connections until closed.
        /// Was `static globalLockGridStart`.
        pub lock_grid_start: Lazy<tokio_util::sync::CancellationToken> = Lazy::new(|| tokio_util::sync::CancellationToken::new());
    }
}
