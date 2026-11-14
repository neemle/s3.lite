//! PORT OF go-src/cmd/metrics-v3-replication.go (109 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::vendor::context::Context;
use std::sync::LazyLock;

pub const replicationAverageActiveWorkers: &str = "average_active_workers";
pub const replicationAverageQueuedBytes: &str = "average_queued_bytes";
pub const replicationAverageQueuedCount: &str = "average_queued_count";
pub const replicationAverageDataTransferRate: &str = "average_data_transfer_rate";
pub const replicationCurrentActiveWorkers: &str = "current_active_workers";
pub const replicationCurrentDataTransferRate: &str = "current_data_transfer_rate";
pub const replicationLastMinuteQueuedBytes: &str = "last_minute_queued_bytes";
pub const replicationLastMinuteQueuedCount: &str = "last_minute_queued_count";
pub const replicationMaxActiveWorkers: &str = "max_active_workers";
pub const replicationMaxQueuedBytes: &str = "max_queued_bytes";
pub const replicationMaxQueuedCount: &str = "max_queued_count";
pub const replicationMaxDataTransferRate: &str = "max_data_transfer_rate";
pub const replicationRecentBacklogCount: &str = "recent_backlog_count";
pub const replicationMRFDroppedOperations: &str = "mrf_dropped_operations_total";
pub const replicationMRFDroppedBytes: &str = "mrf_dropped_bytes_total";

pub static replicationAverageActiveWorkersMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationAverageActiveWorkers, "Average number of active replication workers", &[])
});
pub static replicationAverageQueuedBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationAverageQueuedBytes, "Average number of bytes queued for replication since server start", &[])
});
pub static replicationAverageQueuedCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationAverageQueuedCount, "Average number of objects queued for replication since server start", &[])
});
pub static replicationAverageDataTransferRateMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationAverageDataTransferRate, "Average replication data transfer rate in bytes/sec", &[])
});
pub static replicationCurrentActiveWorkersMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationCurrentActiveWorkers, "Total number of active replication workers", &[])
});
pub static replicationCurrentDataTransferRateMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationCurrentDataTransferRate, "Current replication data transfer rate in bytes/sec", &[])
});
pub static replicationLastMinuteQueuedBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationLastMinuteQueuedBytes, "Number of bytes queued for replication in the last full minute", &[])
});
pub static replicationLastMinuteQueuedCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationLastMinuteQueuedCount, "Number of objects queued for replication in the last full minute", &[])
});
pub static replicationMaxActiveWorkersMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationMaxActiveWorkers, "Maximum number of active replication workers seen since server start", &[])
});
pub static replicationMaxQueuedBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationMaxQueuedBytes, "Maximum number of bytes queued for replication since server start", &[])
});
pub static replicationMaxQueuedCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationMaxQueuedCount, "Maximum number of objects queued for replication since server start", &[])
});
pub static replicationMaxDataTransferRateMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationMaxDataTransferRate, "Maximum replication data transfer rate in bytes/sec seen since server start", &[])
});
pub static replicationRecentBacklogCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(replicationRecentBacklogCount, "Total number of objects seen in replication backlog in the last 5 minutes", &[])
});
pub static replicationMRFDroppedOperationsMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(replicationMRFDroppedOperations, "Total number of replication MRF entries dropped since server start; entries may refer to the same object", &[])
});
pub static replicationMRFDroppedBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewCounterMD(replicationMRFDroppedBytes, "Total known bytes of replication MRF entries dropped since server start; delete entries count as zero bytes", &[])
});

/// loadClusterReplicationMetrics - `MetricsLoaderFn` for cluster replication metrics
/// such as transfer rate and objects queued.
pub fn loadClusterReplicationMetrics(ctx: &Context, m: &mut MetricValues, c: &metricsCache) -> Result<()> {
    let st = match globalReplicationStats.load_full() {
        None => return Ok(()),
        Some(st) => st,
    };

    let qs = st.getNodeQueueStatsSummary();

    let qt = &qs.QStats;
    m.Set(replicationAverageQueuedBytes, qt.Avg.Bytes as f64, &[]);
    m.Set(replicationAverageQueuedCount, qt.Avg.Count as f64, &[]);
    m.Set(replicationMaxQueuedBytes, qt.Max.Bytes as f64, &[]);
    m.Set(replicationMaxQueuedCount, qt.Max.Count as f64, &[]);
    m.Set(replicationLastMinuteQueuedBytes, qt.Curr.Bytes as f64, &[]);
    m.Set(replicationLastMinuteQueuedCount, qt.Curr.Count as f64, &[]);

    let qa = &qs.ActiveWorkers;
    m.Set(replicationAverageActiveWorkers, qa.Avg as f64, &[]);
    m.Set(replicationCurrentActiveWorkers, qa.Curr as f64, &[]);
    m.Set(replicationMaxActiveWorkers, qa.Max as f64, &[]);

    if qs.XferStats.len() > 0 {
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
