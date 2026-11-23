//! madmin-go shim: metrics.go (realtime metrics)

#![warn(unused_must_use)]

mod cpu_stats;
#[cfg(test)]
#[path = "helpers_tests.rs"]
mod tests;

pub mod go_systime;
mod metric_type;
mod constants;
mod metrics;
mod opt_merge;
mod runtime_metrics;
mod float64_histogram;
mod realtime_metrics;
mod scanner_metrics_last_minute;
mod scanner_metrics;
mod disk_io_stats;
mod disk_metric_last_minute;
mod disk_metric;
mod os_metrics_last_minute;
mod os_metrics;
mod batch_job_metrics;
mod job_metric;
mod key_rotation_info;
mod expiration_info;
mod catalog_info;
mod site_resync_metrics;
mod net_metrics;
mod mem_metrics;
mod cpu_metrics;
mod rpc_metrics;

pub use metric_type::MetricType;
pub use constants::{
    METRICS_ALL, METRICS_BATCH_JOBS, METRICS_CPU, METRICS_DISK, METRICS_MEM, METRICS_NONE,
    METRICS_OS, METRICS_RPC, METRICS_RUNTIME, METRICS_SCANNER, METRICS_SITE_RESYNC, METRIC_NET,
};
pub use metrics::Metrics;
pub use runtime_metrics::RuntimeMetrics;
pub use float64_histogram::Float64Histogram;
pub use realtime_metrics::RealtimeMetrics;
pub use scanner_metrics_last_minute::ScannerMetricsLastMinute;
pub use scanner_metrics::ScannerMetrics;
pub use disk_io_stats::DiskIOStats;
pub use disk_metric_last_minute::DiskMetricLastMinute;
pub use disk_metric::DiskMetric;
pub use os_metrics_last_minute::OSMetricsLastMinute;
pub use os_metrics::OSMetrics;
pub use batch_job_metrics::BatchJobMetrics;
pub use job_metric::JobMetric;
pub use key_rotation_info::KeyRotationInfo;
pub use expiration_info::ExpirationInfo;
pub use catalog_info::CatalogInfo;
pub use site_resync_metrics::SiteResyncMetrics;
pub use net_metrics::NetMetrics;
pub use mem_metrics::MemMetrics;
pub use cpu_metrics::CPUMetrics;
pub use rpc_metrics::RPCMetrics;
pub use crate::metrics::cpu_stats::*;
pub use s3lite_kernel::internal::net::NetDevLine;

use opt_merge::{go_zero_time, is_zero_i32, merge_opt, merge_opt_new, merge_timed, merge_timed_map, merge_u64_map, nil_if_empty, null_default, sorted, sorted_opt};
