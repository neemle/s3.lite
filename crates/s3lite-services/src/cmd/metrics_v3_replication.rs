//! PORT OF go-src/cmd/metrics-v3-replication.go (109 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub(crate) const replicationAverageActiveWorkers: &str = "average_active_workers";
pub(crate) const replicationAverageQueuedBytes: &str = "average_queued_bytes";
pub(crate) const replicationAverageQueuedCount: &str = "average_queued_count";
pub(crate) const replicationAverageDataTransferRate: &str = "average_data_transfer_rate";
pub(crate) const replicationCurrentActiveWorkers: &str = "current_active_workers";
pub(crate) const replicationCurrentDataTransferRate: &str = "current_data_transfer_rate";
pub(crate) const replicationLastMinuteQueuedBytes: &str = "last_minute_queued_bytes";
pub(crate) const replicationLastMinuteQueuedCount: &str = "last_minute_queued_count";
pub(crate) const replicationMaxActiveWorkers: &str = "max_active_workers";
pub(crate) const replicationMaxQueuedBytes: &str = "max_queued_bytes";
pub(crate) const replicationMaxQueuedCount: &str = "max_queued_count";
pub(crate) const replicationMaxDataTransferRate: &str = "max_data_transfer_rate";
pub(crate) const replicationRecentBacklogCount: &str = "recent_backlog_count";
pub(crate) const replicationMRFDroppedOperations: &str = "mrf_dropped_operations_total";
pub(crate) const replicationMRFDroppedBytes: &str = "mrf_dropped_bytes_total";

pub(crate) static replicationAverageActiveWorkersMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationAverageActiveWorkers, "Average number of active replication workers", &[])
});
pub(crate) static replicationAverageQueuedBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationAverageQueuedBytes, "Average number of bytes queued for replication since server start", &[])
});
pub(crate) static replicationAverageQueuedCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationAverageQueuedCount, "Average number of objects queued for replication since server start", &[])
});
pub(crate) static replicationAverageDataTransferRateMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationAverageDataTransferRate, "Average replication data transfer rate in bytes/sec", &[])
});
pub(crate) static replicationCurrentActiveWorkersMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationCurrentActiveWorkers, "Total number of active replication workers", &[])
});
pub(crate) static replicationCurrentDataTransferRateMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationCurrentDataTransferRate, "Current replication data transfer rate in bytes/sec", &[])
});
pub(crate) static replicationLastMinuteQueuedBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationLastMinuteQueuedBytes, "Number of bytes queued for replication in the last full minute", &[])
});
pub(crate) static replicationLastMinuteQueuedCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationLastMinuteQueuedCount, "Number of objects queued for replication in the last full minute", &[])
});
pub(crate) static replicationMaxActiveWorkersMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationMaxActiveWorkers, "Maximum number of active replication workers seen since server start", &[])
});
pub(crate) static replicationMaxQueuedBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationMaxQueuedBytes, "Maximum number of bytes queued for replication since server start", &[])
});
pub(crate) static replicationMaxQueuedCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationMaxQueuedCount, "Maximum number of objects queued for replication since server start", &[])
});
pub(crate) static replicationMaxDataTransferRateMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationMaxDataTransferRate, "Maximum replication data transfer rate in bytes/sec seen since server start", &[])
});
pub(crate) static replicationRecentBacklogCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationRecentBacklogCount, "Total number of objects seen in replication backlog in the last 5 minutes", &[])
});
pub(crate) static replicationMRFDroppedOperationsMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(replicationMRFDroppedOperations, "Total number of replication MRF entries dropped since server start; entries may refer to the same object", &[])
});
pub(crate) static replicationMRFDroppedBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(replicationMRFDroppedBytes, "Total known bytes of replication MRF entries dropped since server start; delete entries count as zero bytes", &[])
});

/// loadClusterReplicationMetrics - `MetricsLoaderFn` for cluster replication metrics
/// such as transfer rate and objects queued.
pub(crate) fn loadClusterReplicationMetrics(app: &AppState, _ctx: &Ctx, m: &mut MetricValues, _c: &metricsCache) -> Result<()> {
    let Some(st) = app.repl.replication_stats.load_full() else { return Ok(()) };

    let qs = st.getNodeQueueStatsSummary();

    let qt = &qs.QStats;
    m.Set(replicationAverageQueuedBytes, qt.Avg.Bytes, &[]);
    m.Set(replicationAverageQueuedCount, qt.Avg.Count, &[]);
    m.Set(replicationMaxQueuedBytes, qt.Max.Bytes, &[]);
    m.Set(replicationMaxQueuedCount, qt.Max.Count, &[]);
    m.Set(replicationLastMinuteQueuedBytes, qt.Curr.Bytes, &[]);
    m.Set(replicationLastMinuteQueuedCount, qt.Curr.Count, &[]);

    let qa = &qs.ActiveWorkers;
    m.Set(replicationAverageActiveWorkers, qa.Avg as f64, &[]);
    m.Set(replicationCurrentActiveWorkers, qa.Curr as f64, &[]);
    m.Set(replicationMaxActiveWorkers, qa.Max as f64, &[]);

    if !qs.XferStats.is_empty() {
        let tots = qs.XferStats.get(Total).cloned().unwrap_or_default();
        m.Set(replicationAverageDataTransferRate, tots.Avg, &[]);
        m.Set(replicationCurrentDataTransferRate, tots.Curr, &[]);
        m.Set(replicationMaxDataTransferRate, tots.Peak, &[]);
    }
    m.Set(replicationRecentBacklogCount, qs.MRFStats.LastFailedCount as f64, &[]);
    m.Set(replicationMRFDroppedOperations, qs.MRFStats.TotalDroppedCount as f64, &[]);
    m.Set(replicationMRFDroppedBytes, qs.MRFStats.TotalDroppedBytes as f64, &[]);

    Ok(())
}
