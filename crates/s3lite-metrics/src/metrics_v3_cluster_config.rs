//! PORT OF go-src/cmd/metrics-v3-cluster-config.go (46 lines)
#![warn(unused_must_use)]

use s3lite_service_core::cmd::MetricDescriptor;
use s3lite_service_core::cmd::MetricValues;
use s3lite_service_core::cmd::MetricsCache;
use anyhow::Result;
use s3lite_service_core::cmd::metrics_log_if;
use s3lite_service_core::cmd::new_gauge_md;
use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub(crate) const CONFIG_RRS_PARITY: &str = "rrs_parity";
pub(crate) const CONFIG_STANDARD_PARITY: &str = "standard_parity";

pub(crate) static CONFIG_RRS_PARITY_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(CONFIG_RRS_PARITY, "Reduced redundancy storage class parity", &[])
});
pub(crate) static CONFIG_STANDARD_PARITY_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(CONFIG_STANDARD_PARITY, "Standard storage class parity", &[])
});

/// loadClusterConfigMetrics - `MetricsLoaderFn` for cluster config
/// such as standard and RRS parity.
pub(crate) fn load_cluster_config_metrics(ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache) -> Result<()> {
    if let Ok(cluster_drive_metrics) = cache.cluster_drive_metrics.get_value().inspect_err(|error| metrics_log_if(ctx, Some(error), &[])) {
        metrics.set(CONFIG_STANDARD_PARITY, cluster_drive_metrics.storage_info.backend.standard_sc_parity as f64, &[]);
        metrics.set(CONFIG_RRS_PARITY, cluster_drive_metrics.storage_info.backend.rrsc_parity as f64, &[]);
    }

    Ok(())
}
