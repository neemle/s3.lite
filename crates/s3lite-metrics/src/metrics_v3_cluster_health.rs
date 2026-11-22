//! PORT OF go-src/cmd/metrics-v3-cluster-health.go (109 lines)
#![warn(unused_must_use)]

use s3lite_service_core::cmd::MetricDescriptor;
use s3lite_service_core::cmd::MetricValues;
use s3lite_service_core::cmd::MetricsCache;
use anyhow::Result;
use s3lite_service_core::cmd::get_total_capacity;
use s3lite_service_core::cmd::get_total_capacity_free;
use s3lite_service_core::cmd::get_total_usable_capacity;
use s3lite_service_core::cmd::get_total_usable_capacity_free;
use s3lite_service_core::cmd::new_gauge_md;
use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub(crate) const HEALTH_DRIVES_OFFLINE_COUNT: &str = "drives_offline_count";
pub(crate) const HEALTH_DRIVES_ONLINE_COUNT: &str = "drives_online_count";
pub(crate) const HEALTH_DRIVES_COUNT: &str = "drives_count";

pub(crate) static HEALTH_DRIVES_OFFLINE_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(HEALTH_DRIVES_OFFLINE_COUNT, "Count of offline drives in the cluster", &[])
});
pub(crate) static HEALTH_DRIVES_ONLINE_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(HEALTH_DRIVES_ONLINE_COUNT, "Count of online drives in the cluster", &[])
});
pub(crate) static HEALTH_DRIVES_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(HEALTH_DRIVES_COUNT, "Count of all drives in the cluster", &[])
});

/// loadClusterHealthDriveMetrics - `MetricsLoaderFn` for cluster storage drive metrics
/// such as online, offline and total drives.
pub(crate) fn load_cluster_health_drive_metrics(_ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache) -> Result<()> {
    let cluster_drive_metrics = cache.cluster_drive_metrics.get_value().unwrap_or_default();

    metrics.set(HEALTH_DRIVES_OFFLINE_COUNT, cluster_drive_metrics.offline_drives as f64, &[]);
    metrics.set(HEALTH_DRIVES_ONLINE_COUNT, cluster_drive_metrics.online_drives as f64, &[]);
    metrics.set(HEALTH_DRIVES_COUNT, cluster_drive_metrics.total_drives as f64, &[]);

    Ok(())
}

pub(crate) const HEALTH_NODES_OFFLINE_COUNT: &str = "nodes_offline_count";
pub(crate) const HEALTH_NODES_ONLINE_COUNT: &str = "nodes_online_count";

pub(crate) static HEALTH_NODES_OFFLINE_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(HEALTH_NODES_OFFLINE_COUNT, "Count of offline nodes in the cluster", &[])
});
pub(crate) static HEALTH_NODES_ONLINE_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(HEALTH_NODES_ONLINE_COUNT, "Count of online nodes in the cluster", &[])
});

/// loadClusterHealthNodeMetrics - `MetricsLoaderFn` for cluster health node
/// metrics.
pub(crate) fn load_cluster_health_node_metrics(_ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache) -> Result<()> {
    let nodes_up_down = cache.nodes_up_down.get_value().unwrap_or_default();

    metrics.set(HEALTH_NODES_OFFLINE_COUNT, nodes_up_down.offline as f64, &[]);
    metrics.set(HEALTH_NODES_ONLINE_COUNT, nodes_up_down.online as f64, &[]);

    Ok(())
}

pub(crate) const HEALTH_CAPACITY_RAW_TOTAL_BYTES: &str = "capacity_raw_total_bytes";
pub(crate) const HEALTH_CAPACITY_RAW_FREE_BYTES: &str = "capacity_raw_free_bytes";
pub(crate) const HEALTH_CAPACITY_USABLE_TOTAL_BYTES: &str = "capacity_usable_total_bytes";
pub(crate) const HEALTH_CAPACITY_USABLE_FREE_BYTES: &str = "capacity_usable_free_bytes";

pub(crate) static HEALTH_CAPACITY_RAW_TOTAL_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(HEALTH_CAPACITY_RAW_TOTAL_BYTES, "Total cluster raw storage capacity in bytes", &[])
});
pub(crate) static HEALTH_CAPACITY_RAW_FREE_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(HEALTH_CAPACITY_RAW_FREE_BYTES, "Total cluster raw storage free in bytes", &[])
});
pub(crate) static HEALTH_CAPACITY_USABLE_TOTAL_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(HEALTH_CAPACITY_USABLE_TOTAL_BYTES, "Total cluster usable storage capacity in bytes", &[])
});
pub(crate) static HEALTH_CAPACITY_USABLE_FREE_BYTES_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(HEALTH_CAPACITY_USABLE_FREE_BYTES, "Total cluster usable storage free in bytes", &[])
});

/// loadClusterHealthCapacityMetrics - `MetricsLoaderFn` for cluster storage
/// capacity metrics.
pub(crate) fn load_cluster_health_capacity_metrics(_ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache) -> Result<()> {
    let cluster_drive_metrics = cache.cluster_drive_metrics.get_value().unwrap_or_default();

    let storage_info = cluster_drive_metrics.storage_info;

    metrics.set(HEALTH_CAPACITY_RAW_TOTAL_BYTES, get_total_capacity(&storage_info.disks) as f64, &[]);
    metrics.set(HEALTH_CAPACITY_RAW_FREE_BYTES, get_total_capacity_free(&storage_info.disks) as f64, &[]);
    metrics.set(HEALTH_CAPACITY_USABLE_TOTAL_BYTES, get_total_usable_capacity(&storage_info.disks, &storage_info) as f64, &[]);
    metrics.set(HEALTH_CAPACITY_USABLE_FREE_BYTES, get_total_usable_capacity_free(&storage_info.disks, &storage_info) as f64, &[]);

    Ok(())
}
