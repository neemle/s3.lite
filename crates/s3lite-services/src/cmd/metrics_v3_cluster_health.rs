//! PORT OF go-src/cmd/metrics-v3-cluster-health.go (109 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub(crate) const healthDrivesOfflineCount: &str = "drives_offline_count";
pub(crate) const healthDrivesOnlineCount: &str = "drives_online_count";
pub(crate) const healthDrivesCount: &str = "drives_count";

pub(crate) static healthDrivesOfflineCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(healthDrivesOfflineCount, "Count of offline drives in the cluster", &[])
});
pub(crate) static healthDrivesOnlineCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(healthDrivesOnlineCount, "Count of online drives in the cluster", &[])
});
pub(crate) static healthDrivesCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(healthDrivesCount, "Count of all drives in the cluster", &[])
});

/// loadClusterHealthDriveMetrics - `MetricsLoaderFn` for cluster storage drive metrics
/// such as online, offline and total drives.
pub(crate) fn loadClusterHealthDriveMetrics(_ctx: &Ctx, m: &mut MetricValues, c: &metricsCache) -> Result<()> {
    let clusterDriveMetrics = c.clusterDriveMetrics.Get().unwrap_or_default();

    m.Set(healthDrivesOfflineCount, clusterDriveMetrics.offlineDrives as f64, &[]);
    m.Set(healthDrivesOnlineCount, clusterDriveMetrics.onlineDrives as f64, &[]);
    m.Set(healthDrivesCount, clusterDriveMetrics.totalDrives as f64, &[]);

    Ok(())
}

pub(crate) const healthNodesOfflineCount: &str = "nodes_offline_count";
pub(crate) const healthNodesOnlineCount: &str = "nodes_online_count";

pub(crate) static healthNodesOfflineCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(healthNodesOfflineCount, "Count of offline nodes in the cluster", &[])
});
pub(crate) static healthNodesOnlineCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(healthNodesOnlineCount, "Count of online nodes in the cluster", &[])
});

/// loadClusterHealthNodeMetrics - `MetricsLoaderFn` for cluster health node
/// metrics.
pub(crate) fn loadClusterHealthNodeMetrics(_ctx: &Ctx, m: &mut MetricValues, c: &metricsCache) -> Result<()> {
    let nodesUpDown = c.nodesUpDown.Get().unwrap_or_default();

    m.Set(healthNodesOfflineCount, nodesUpDown.Offline as f64, &[]);
    m.Set(healthNodesOnlineCount, nodesUpDown.Online as f64, &[]);

    Ok(())
}

pub(crate) const healthCapacityRawTotalBytes: &str = "capacity_raw_total_bytes";
pub(crate) const healthCapacityRawFreeBytes: &str = "capacity_raw_free_bytes";
pub(crate) const healthCapacityUsableTotalBytes: &str = "capacity_usable_total_bytes";
pub(crate) const healthCapacityUsableFreeBytes: &str = "capacity_usable_free_bytes";

pub(crate) static healthCapacityRawTotalBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(healthCapacityRawTotalBytes, "Total cluster raw storage capacity in bytes", &[])
});
pub(crate) static healthCapacityRawFreeBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(healthCapacityRawFreeBytes, "Total cluster raw storage free in bytes", &[])
});
pub(crate) static healthCapacityUsableTotalBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(healthCapacityUsableTotalBytes, "Total cluster usable storage capacity in bytes", &[])
});
pub(crate) static healthCapacityUsableFreeBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(healthCapacityUsableFreeBytes, "Total cluster usable storage free in bytes", &[])
});

/// loadClusterHealthCapacityMetrics - `MetricsLoaderFn` for cluster storage
/// capacity metrics.
pub(crate) fn loadClusterHealthCapacityMetrics(_ctx: &Ctx, m: &mut MetricValues, c: &metricsCache) -> Result<()> {
    let clusterDriveMetrics = c.clusterDriveMetrics.Get().unwrap_or_default();

    let storageInfo = clusterDriveMetrics.storageInfo;

    m.Set(healthCapacityRawTotalBytes, GetTotalCapacity(&storageInfo.Disks) as f64, &[]);
    m.Set(healthCapacityRawFreeBytes, GetTotalCapacityFree(&storageInfo.Disks) as f64, &[]);
    m.Set(healthCapacityUsableTotalBytes, GetTotalUsableCapacity(&storageInfo.Disks, &storageInfo) as f64, &[]);
    m.Set(healthCapacityUsableFreeBytes, GetTotalUsableCapacityFree(&storageInfo.Disks, &storageInfo) as f64, &[]);

    Ok(())
}
