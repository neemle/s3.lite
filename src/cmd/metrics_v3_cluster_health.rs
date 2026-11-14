//! PORT OF go-src/cmd/metrics-v3-cluster-health.go (109 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::vendor::context::Context;
use std::sync::LazyLock;

pub const healthDrivesOfflineCount: &str = "drives_offline_count";
pub const healthDrivesOnlineCount: &str = "drives_online_count";
pub const healthDrivesCount: &str = "drives_count";

pub static healthDrivesOfflineCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(healthDrivesOfflineCount, "Count of offline drives in the cluster", &[])
});
pub static healthDrivesOnlineCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(healthDrivesOnlineCount, "Count of online drives in the cluster", &[])
});
pub static healthDrivesCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(healthDrivesCount, "Count of all drives in the cluster", &[])
});

/// loadClusterHealthDriveMetrics - `MetricsLoaderFn` for cluster storage drive metrics
/// such as online, offline and total drives.
pub fn loadClusterHealthDriveMetrics(ctx: &Context, m: &mut MetricValues, c: &metricsCache) -> Result<()> {
    let clusterDriveMetrics = c.clusterDriveMetrics.Get().unwrap_or_default();

    m.Set(healthDrivesOfflineCount, clusterDriveMetrics.offlineDrives as f64, &[]);
    m.Set(healthDrivesOnlineCount, clusterDriveMetrics.onlineDrives as f64, &[]);
    m.Set(healthDrivesCount, clusterDriveMetrics.totalDrives as f64, &[]);

    Ok(())
}

pub const healthNodesOfflineCount: &str = "nodes_offline_count";
pub const healthNodesOnlineCount: &str = "nodes_online_count";

pub static healthNodesOfflineCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(healthNodesOfflineCount, "Count of offline nodes in the cluster", &[])
});
pub static healthNodesOnlineCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(healthNodesOnlineCount, "Count of online nodes in the cluster", &[])
});

/// loadClusterHealthNodeMetrics - `MetricsLoaderFn` for cluster health node
/// metrics.
pub fn loadClusterHealthNodeMetrics(ctx: &Context, m: &mut MetricValues, c: &metricsCache) -> Result<()> {
    let nodesUpDown = c.nodesUpDown.Get().unwrap_or_default();

    m.Set(healthNodesOfflineCount, nodesUpDown.Offline as f64, &[]);
    m.Set(healthNodesOnlineCount, nodesUpDown.Online as f64, &[]);

    Ok(())
}

pub const healthCapacityRawTotalBytes: &str = "capacity_raw_total_bytes";
pub const healthCapacityRawFreeBytes: &str = "capacity_raw_free_bytes";
pub const healthCapacityUsableTotalBytes: &str = "capacity_usable_total_bytes";
pub const healthCapacityUsableFreeBytes: &str = "capacity_usable_free_bytes";

pub static healthCapacityRawTotalBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(healthCapacityRawTotalBytes, "Total cluster raw storage capacity in bytes", &[])
});
pub static healthCapacityRawFreeBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(healthCapacityRawFreeBytes, "Total cluster raw storage free in bytes", &[])
});
pub static healthCapacityUsableTotalBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(healthCapacityUsableTotalBytes, "Total cluster usable storage capacity in bytes", &[])
});
pub static healthCapacityUsableFreeBytesMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(healthCapacityUsableFreeBytes, "Total cluster usable storage free in bytes", &[])
});

/// loadClusterHealthCapacityMetrics - `MetricsLoaderFn` for cluster storage
/// capacity metrics.
pub fn loadClusterHealthCapacityMetrics(ctx: &Context, m: &mut MetricValues, c: &metricsCache) -> Result<()> {
    let clusterDriveMetrics = c.clusterDriveMetrics.Get().unwrap_or_default();

    let storageInfo = clusterDriveMetrics.storageInfo;

    m.Set(healthCapacityRawTotalBytes, GetTotalCapacity(&storageInfo.Disks) as f64, &[]);
    m.Set(healthCapacityRawFreeBytes, GetTotalCapacityFree(&storageInfo.Disks) as f64, &[]);
    m.Set(healthCapacityUsableTotalBytes, GetTotalUsableCapacity(&storageInfo.Disks, &storageInfo) as f64, &[]);
    m.Set(healthCapacityUsableFreeBytes, GetTotalUsableCapacityFree(&storageInfo.Disks, &storageInfo) as f64, &[]);

    Ok(())
}
