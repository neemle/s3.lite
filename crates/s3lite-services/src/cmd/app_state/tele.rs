//! AppState context `tele`: Trace bus, request statistics, metric collectors, profiler, bootstrap tracer.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use std::time::UNIX_EPOCH;
use std::sync::LazyLock;
use crate::madmin;
use crate::internal::pubsub;
use parking_lot::{Mutex as PLMutex, RwLock as PLRwLock};
use crate::internal::config::drive;

s3lite_state::state_struct! {
    /// Trace bus, request statistics, metric collectors, profiler, bootstrap tracer.
    pub struct TeleState {
        /// Was `static globalBootstrapTracer`.
        pub bootstrap_tracer: LazyLock<bootstrapTracer> = LazyLock::new(|| bootstrapTracer::default());
        /// Global bucket network and API statistics
        /// Was `static globalBucketConnStats`.
        pub bucket_conn_stats: LazyLock<Arc<bucketConnStats>> = LazyLock::new(|| newBucketConnStats());
        /// Was `static globalBucketHTTPStats`.
        pub bucket_http_stats: LazyLock<Arc<bucketHTTPStats>> = LazyLock::new(|| newBucketHTTPStats());
        /// Global server's network statistics
        /// Was `static globalConnStats`.
        pub conn_stats: LazyLock<Arc<connStats>> = LazyLock::new(|| newConnStats());
        /// global console system to send console logs to
        /// registered listeners
        /// Was `static globalConsoleSys`.
        pub console_sys: Svc<HTTPConsoleLoggerSys> = Svc::new();
        /// Global HTTP request statistics
        /// Was `static globalHTTPStats`.
        pub http_stats: LazyLock<Arc<HTTPStats>> = LazyLock::new(|| newHTTPStats());
        /// global Trace system to send HTTP request/response
        /// and Storage/OS calls info to registered listeners.
        /// Was `static globalTrace`.
        pub trace: LazyLock<Arc<pubsub::PubSub<madmin::TraceInfo, madmin::TraceType>>> = LazyLock::new(|| pubsub::New::<madmin::TraceInfo, madmin::TraceType>(8));
        /// The counters of the OS calls of every local drive; the drives reach them through `RootXlStorageHost`.
        /// Was `static globalOSMetrics` (of the drive crate).
        pub os_metrics: LazyLock<Arc<osMetrics>> = LazyLock::new(|| Arc::new(osMetrics::default()));
        /// Was `static lastDriveStatsRefresh`.
        pub last_drive_stats_refresh: LazyLock<PLRwLock<SystemTime>> = LazyLock::new(|| PLRwLock::new(SystemTime::UNIX_EPOCH));
        /// initial values for drives (at the time  of server startup)
        /// used for calculating avg values for drive metrics
        /// Was `static latestDriveStats`.
        pub latest_drive_stats: LazyLock<PLRwLock<HashMap<String, madmin::DiskIOStats>>> = LazyLock::new(|| PLRwLock::new(HashMap::new()));
        /// Was `static latestDriveStatsMu`.
        pub latest_drive_stats_mu: PLRwLock<()> = PLRwLock::new(());
        /// Was `static resourceCollector`.
        pub resource_collector: LazyLock<PLRwLock<Option<Arc<srvResourceCollector>>>> = LazyLock::new(|| PLRwLock::new(None));
        /// Was `static resourceMetricsGroups`.
        pub resource_metrics_groups: LazyLock<PLRwLock<Vec<Arc<MetricsGroupV2>>>> = LazyLock::new(|| PLRwLock::new(Vec::new()));
        /// resourceMetricsHelpMap maps metric name to its help string
        /// Was `static resourceMetricsHelpMap`.
        pub resource_metrics_help_map: LazyLock<PLRwLock<HashMap<MetricName, String>>> = LazyLock::new(|| PLRwLock::new(HashMap::new()));
        /// resourceMetricsMap is a map of subsystem to its metrics
        /// Was `static resourceMetricsMap`.
        pub resource_metrics_map: LazyLock<PLRwLock<HashMap<MetricSubsystem, ResourceMetrics>>> = LazyLock::new(|| PLRwLock::new(HashMap::new()));
        /// Was `static resourceMetricsMapMu`.
        pub resource_metrics_map_mu: PLRwLock<()> = PLRwLock::new(());
        /// Was `static bucketCollector`.
        pub bucket_collector: LazyLock<PLRwLock<Option<Arc<srvBucketCollector>>>> = LazyLock::new(|| PLRwLock::new(None));
        /// Was `static bucketPeerMetricsGroups`.
        pub bucket_peer_metrics_groups: LazyLock<PLRwLock<Vec<Arc<MetricsGroupV2>>>> = LazyLock::new(|| PLRwLock::new(Vec::new()));
        /// Was `static clusterCollector`.
        pub cluster_collector: LazyLock<PLRwLock<Option<Arc<srvClusterCollector>>>> = LazyLock::new(|| PLRwLock::new(None));
        /// Was `static nodeCollector`.
        pub node_collector: LazyLock<PLRwLock<Option<Arc<srvNodeCollector>>>> = LazyLock::new(|| PLRwLock::new(None));
        /// Was `static peerMetricsGroups`.
        pub peer_metrics_groups: LazyLock<PLRwLock<Vec<Arc<MetricsGroupV2>>>> = LazyLock::new(|| PLRwLock::new(Vec::new()));
        /// Global profiler to be used by service go-routine.
        /// TODO(port): Go has a bare map + sync.Mutex; here the map is itself behind a Mutex (callers adapt)
        /// Was `static globalProfiler`.
        pub profiler: LazyLock<parking_lot::Mutex<HashMap<String, Box<dyn srvProfiler>>>> = LazyLock::new(|| parking_lot::Mutex::new(HashMap::new()));
        /// Was `static globalProfilerMu`.
        pub profiler_mu: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
    }
}
