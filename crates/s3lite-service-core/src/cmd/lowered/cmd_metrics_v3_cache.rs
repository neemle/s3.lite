//! Items lowered out of `cmd/metrics_v3_cache` so that the crates form a DAG (services split, phase A).

use std::sync::Arc;
use s3lite_types::cmd::DataUsageInfo;
use std::collections::HashMap;
use s3lite_types::reloc::erasure::HealthResult;
use s3lite_kernel::domain::kernel::cachevalue;
use s3lite_admin_types as admin_types;

/// metricsCache - cache for metrics.
///
/// When serving metrics, this cache is passed to the MetricsLoaderFn.
///
/// This cache is used for metrics that would result in network/storage calls.
pub struct MetricsCache {
    pub data_usage_info: Arc<cachevalue::Cache<DataUsageInfo>>,
    pub eset_health_result: Arc<cachevalue::Cache<HealthResult>>,
    pub drive_metrics: Arc<cachevalue::Cache<StorageMetrics>>,
    pub memory_metrics: Arc<cachevalue::Cache<admin_types::MemInfo>>,
    pub cpu_metrics: Arc<cachevalue::Cache<admin_types::CPUMetrics>>,
    pub cluster_drive_metrics: Arc<cachevalue::Cache<StorageMetrics>>,
    pub nodes_up_down: Arc<cachevalue::Cache<NodesOnline>>,
}

#[derive(Debug, Clone, Default)]
pub struct NodesOnline {
    pub online: isize,
    pub offline: isize,
}

#[derive(Debug, Clone, Default)]
pub struct DriveIOStatMetrics {
    pub reads_per_sec: f64,
    pub reads_kb_per_sec: f64,
    pub reads_await: f64,
    pub writes_per_sec: f64,
    pub writes_kb_per_sec: f64,
    pub writes_await: f64,
    pub perc_util: f64,
}

/// storageMetrics - cached storage metrics.
#[derive(Debug, Clone, Default)]
pub struct StorageMetrics {
    pub storage_info: admin_types::StorageInfo,
    pub io_stats: HashMap<String, DriveIOStatMetrics>,
    pub online_drives: isize,
    pub offline_drives: isize,
    pub total_drives: isize,
}
