//! PORT OF go-src/cmd/metrics-v3-replication.go (109 lines)
#![warn(unused_must_use)]

use s3lite_service_core::cmd::ReplState;
use s3lite_service_core::cmd::AppState;
use s3lite_service_core::cmd::MetricDescriptor;
use s3lite_service_core::cmd::MetricValues;
use s3lite_service_core::cmd::MetricsCache;
use s3lite_types::cmd::ReplQNodeStats;
use anyhow::Result;
use s3lite_types::cmd::TOTAL;
use s3lite_service_core::cmd::new_counter_md;
use s3lite_service_core::cmd::new_gauge_md;
use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub(crate) const REPLICATION_AVERAGE_ACTIVE_WORKERS: &str = "average_active_workers";
pub(crate) const REPLICATION_AVERAGE_QUEUED_BYTES: &str = "average_queued_bytes";
pub(crate) const REPLICATION_AVERAGE_QUEUED_COUNT: &str = "average_queued_count";
pub(crate) const REPLICATION_AVERAGE_DATA_TRANSFER_RATE: &str = "average_data_transfer_rate";
pub(crate) const REPLICATION_CURRENT_ACTIVE_WORKERS: &str = "current_active_workers";
pub(crate) const REPLICATION_CURRENT_DATA_TRANSFER_RATE: &str = "current_data_transfer_rate";
pub(crate) const REPLICATION_LAST_MINUTE_QUEUED_BYTES: &str = "last_minute_queued_bytes";
pub(crate) const REPLICATION_LAST_MINUTE_QUEUED_COUNT: &str = "last_minute_queued_count";
pub(crate) const REPLICATION_MAX_ACTIVE_WORKERS: &str = "max_active_workers";
pub(crate) const REPLICATION_MAX_QUEUED_BYTES: &str = "max_queued_bytes";
pub(crate) const REPLICATION_MAX_QUEUED_COUNT: &str = "max_queued_count";
pub(crate) const REPLICATION_MAX_DATA_TRANSFER_RATE: &str = "max_data_transfer_rate";
pub(crate) const REPLICATION_RECENT_BACKLOG_COUNT: &str = "recent_backlog_count";
pub(crate) const REPLICATION_MRF_DROPPED_OPERATIONS: &str = "mrf_dropped_operations_total";
pub(crate) const REPLICATION_MRF_DROPPED_BYTES: &str = "mrf_dropped_bytes_total";

pub(crate) static REPLICATION_AVERAGE_ACTIVE_WORKERS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(REPLICATION_AVERAGE_ACTIVE_WORKERS, "Average number of active replication workers", &[])
});
pub(crate) static REPLICATION_AVERAGE_QUEUED_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(REPLICATION_AVERAGE_QUEUED_BYTES, "Average number of bytes queued for replication since server start", &[])
});
pub(crate) static REPLICATION_AVERAGE_QUEUED_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(REPLICATION_AVERAGE_QUEUED_COUNT, "Average number of objects queued for replication since server start", &[])
});
pub(crate) static REPLICATION_AVERAGE_DATA_TRANSFER_RATE_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(REPLICATION_AVERAGE_DATA_TRANSFER_RATE, "Average replication data transfer rate in bytes/sec", &[])
});
pub(crate) static REPLICATION_CURRENT_ACTIVE_WORKERS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(REPLICATION_CURRENT_ACTIVE_WORKERS, "Total number of active replication workers", &[])
});
pub(crate) static REPLICATION_CURRENT_DATA_TRANSFER_RATE_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(REPLICATION_CURRENT_DATA_TRANSFER_RATE, "Current replication data transfer rate in bytes/sec", &[])
});
pub(crate) static REPLICATION_LAST_MINUTE_QUEUED_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(REPLICATION_LAST_MINUTE_QUEUED_BYTES, "Number of bytes queued for replication in the last full minute", &[])
});
pub(crate) static REPLICATION_LAST_MINUTE_QUEUED_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(REPLICATION_LAST_MINUTE_QUEUED_COUNT, "Number of objects queued for replication in the last full minute", &[])
});
pub(crate) static REPLICATION_MAX_ACTIVE_WORKERS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(REPLICATION_MAX_ACTIVE_WORKERS, "Maximum number of active replication workers seen since server start", &[])
});
pub(crate) static REPLICATION_MAX_QUEUED_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(REPLICATION_MAX_QUEUED_BYTES, "Maximum number of bytes queued for replication since server start", &[])
});
pub(crate) static REPLICATION_MAX_QUEUED_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(REPLICATION_MAX_QUEUED_COUNT, "Maximum number of objects queued for replication since server start", &[])
});
pub(crate) static REPLICATION_MAX_DATA_TRANSFER_RATE_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(REPLICATION_MAX_DATA_TRANSFER_RATE, "Maximum replication data transfer rate in bytes/sec seen since server start", &[])
});
pub(crate) static REPLICATION_RECENT_BACKLOG_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(REPLICATION_RECENT_BACKLOG_COUNT, "Total number of objects seen in replication backlog in the last 5 minutes", &[])
});
pub(crate) static REPLICATION_MRF_DROPPED_OPERATIONS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_counter_md(REPLICATION_MRF_DROPPED_OPERATIONS, "Total number of replication MRF entries dropped since server start; entries may refer to the same object", &[])
});
pub(crate) static REPLICATION_MRF_DROPPED_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_counter_md(REPLICATION_MRF_DROPPED_BYTES, "Total known bytes of replication MRF entries dropped since server start; delete entries count as zero bytes", &[])
});

/// loadClusterReplicationMetrics - `MetricsLoaderFn` for cluster replication metrics
/// such as transfer rate and objects queued.
pub(crate) fn load_cluster_replication_metrics(repl: &ReplState, _ctx: &Ctx, metrics: &mut MetricValues, _c: &MetricsCache) -> Result<()> {
    repl.replication_stats.clone().iter().for_each(|state| set_queue_metrics(metrics, &state.get_node_queue_stats_summary()));
    Ok(())
}

/// Sets the metrics of the replication queue of a node.
fn set_queue_metrics(metrics: &mut MetricValues, qs: &ReplQNodeStats) {
    let qt = &qs.q_stats;
    metrics.set(REPLICATION_AVERAGE_QUEUED_BYTES, qt.avg.bytes, &[]);
    metrics.set(REPLICATION_AVERAGE_QUEUED_COUNT, qt.avg.count, &[]);
    metrics.set(REPLICATION_MAX_QUEUED_BYTES, qt.max.bytes, &[]);
    metrics.set(REPLICATION_MAX_QUEUED_COUNT, qt.max.count, &[]);
    metrics.set(REPLICATION_LAST_MINUTE_QUEUED_BYTES, qt.curr.bytes, &[]);
    metrics.set(REPLICATION_LAST_MINUTE_QUEUED_COUNT, qt.curr.count, &[]);

    let qa = &qs.active_workers;
    metrics.set(REPLICATION_AVERAGE_ACTIVE_WORKERS, qa.avg as f64, &[]);
    metrics.set(REPLICATION_CURRENT_ACTIVE_WORKERS, qa.curr as f64, &[]);
    metrics.set(REPLICATION_MAX_ACTIVE_WORKERS, qa.max as f64, &[]);

    if !qs.xfer_stats.is_empty() {
        let tots = qs.xfer_stats.get(TOTAL).cloned().unwrap_or_default();
        metrics.set(REPLICATION_AVERAGE_DATA_TRANSFER_RATE, tots.avg, &[]);
        metrics.set(REPLICATION_CURRENT_DATA_TRANSFER_RATE, tots.curr, &[]);
        metrics.set(REPLICATION_MAX_DATA_TRANSFER_RATE, tots.peak, &[]);
    }
    metrics.set(REPLICATION_RECENT_BACKLOG_COUNT, qs.mrf_stats.last_failed_count as f64, &[]);
    metrics.set(REPLICATION_MRF_DROPPED_OPERATIONS, qs.mrf_stats.total_dropped_count as f64, &[]);
    metrics.set(REPLICATION_MRF_DROPPED_BYTES, qs.mrf_stats.total_dropped_bytes as f64, &[]);
}

#[cfg(test)]
mod tests;
