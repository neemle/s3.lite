//! AppState context `tele`: Trace bus, request statistics, metric collectors, profiler, bootstrap tracer.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use std::time::UNIX_EPOCH;
use once_cell::sync::Lazy;
use crate::madmin;
use crate::internal::pubsub;
use parking_lot::{Mutex as PLMutex, RwLock as PLRwLock};
use crate::internal::config::drive;

s3lite_state::state_struct! {
    /// Trace bus, request statistics, metric collectors, profiler, bootstrap tracer.
    pub struct TeleState {
        /// Was `static globalBootstrapTracer`.
        pub bootstrap_tracer: Lazy<bootstrapTracer> = Lazy::new(|| bootstrapTracer::default());
        /// Global bucket network and API statistics
        /// Was `static globalBucketConnStats`.
        pub bucket_conn_stats: Lazy<Arc<bucketConnStats>> = Lazy::new(|| newBucketConnStats());
        /// Was `static globalBucketHTTPStats`.
        pub bucket_http_stats: Lazy<Arc<bucketHTTPStats>> = Lazy::new(|| newBucketHTTPStats());
        /// Global server's network statistics
        /// Was `static globalConnStats`.
        pub conn_stats: Lazy<Arc<connStats>> = Lazy::new(|| newConnStats());
        /// global console system to send console logs to
        /// registered listeners
        /// Was `static globalConsoleSys`.
        pub console_sys: Svc<HTTPConsoleLoggerSys> = Svc::new();
        /// Global HTTP request statistics
        /// Was `static globalHTTPStats`.
        pub http_stats: Lazy<Arc<HTTPStats>> = Lazy::new(|| newHTTPStats());
        /// global Trace system to send HTTP request/response
        /// and Storage/OS calls info to registered listeners.
        /// Was `static globalTrace`.
        pub trace: Lazy<Arc<pubsub::PubSub<madmin::TraceInfo, madmin::TraceType>>> = Lazy::new(|| pubsub::New::<madmin::TraceInfo, madmin::TraceType>(8));
        /// The counters of the OS calls of every local drive; the drives reach them through `RootXlStorageHost`.
        /// Was `static globalOSMetrics` (of the drive crate).
        pub os_metrics: Lazy<Arc<osMetrics>> = Lazy::new(|| Arc::new(osMetrics::default()));
        /// Was `static lastDriveStatsRefresh`.
        pub last_drive_stats_refresh: Lazy<PLRwLock<SystemTime>> = Lazy::new(|| PLRwLock::new(SystemTime::UNIX_EPOCH));
        /// initial values for drives (at the time  of server startup)
        /// used for calculating avg values for drive metrics
        /// Was `static latestDriveStats`.
        pub latest_drive_stats: Lazy<PLRwLock<HashMap<String, madmin::DiskIOStats>>> = Lazy::new(|| PLRwLock::new(HashMap::new()));
        /// Was `static latestDriveStatsMu`.
        pub latest_drive_stats_mu: PLRwLock<()> = PLRwLock::new(());
        /// Was `static resourceCollector`.
        pub resource_collector: Lazy<PLRwLock<Option<Arc<srvResourceCollector>>>> = Lazy::new(|| PLRwLock::new(None));
        /// Was `static resourceMetricsGroups`.
        pub resource_metrics_groups: Lazy<PLRwLock<Vec<Arc<MetricsGroupV2>>>> = Lazy::new(|| PLRwLock::new(Vec::new()));
        /// resourceMetricsHelpMap maps metric name to its help string
        /// Was `static resourceMetricsHelpMap`.
        pub resource_metrics_help_map: Lazy<PLRwLock<HashMap<MetricName, String>>> = Lazy::new(|| PLRwLock::new(HashMap::new()));
        /// resourceMetricsMap is a map of subsystem to its metrics
        /// Was `static resourceMetricsMap`.
        pub resource_metrics_map: Lazy<PLRwLock<HashMap<MetricSubsystem, ResourceMetrics>>> = Lazy::new(|| PLRwLock::new(HashMap::new()));
        /// Was `static resourceMetricsMapMu`.
        pub resource_metrics_map_mu: PLRwLock<()> = PLRwLock::new(());
        /// Was `static bucketCollector`.
        pub bucket_collector: Lazy<PLRwLock<Option<Arc<srvBucketCollector>>>> = Lazy::new(|| PLRwLock::new(None));
        /// Was `static bucketPeerMetricsGroups`.
        pub bucket_peer_metrics_groups: Lazy<PLRwLock<Vec<Arc<MetricsGroupV2>>>> = Lazy::new(|| PLRwLock::new(Vec::new()));
        /// Was `static clusterCollector`.
        pub cluster_collector: Lazy<PLRwLock<Option<Arc<srvClusterCollector>>>> = Lazy::new(|| PLRwLock::new(None));
        /// Was `static nodeCollector`.
        pub node_collector: Lazy<PLRwLock<Option<Arc<srvNodeCollector>>>> = Lazy::new(|| PLRwLock::new(None));
        /// Was `static peerMetricsGroups`.
        pub peer_metrics_groups: Lazy<PLRwLock<Vec<Arc<MetricsGroupV2>>>> = Lazy::new(|| PLRwLock::new(Vec::new()));
        /// Global profiler to be used by service go-routine.
        /// TODO(port): Go has a bare map + sync.Mutex; here the map is itself behind a Mutex (callers adapt)
        /// Was `static globalProfiler`.
        pub profiler: Lazy<parking_lot::Mutex<HashMap<String, Box<dyn srvProfiler>>>> = Lazy::new(|| parking_lot::Mutex::new(HashMap::new()));
        /// Was `static globalProfilerMu`.
        pub profiler_mu: parking_lot::Mutex<()> = parking_lot::const_mutex(());
    }
}
