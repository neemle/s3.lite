//! PORT OF go-src/cmd/metrics-v3-cluster-config.go (46 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub(crate) const configRRSParity: &str = "rrs_parity";
pub(crate) const configStandardParity: &str = "standard_parity";

pub(crate) static configRRSParityMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(configRRSParity, "Reduced redundancy storage class parity", &[])
});
pub(crate) static configStandardParityMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(configStandardParity, "Standard storage class parity", &[])
});

/// loadClusterConfigMetrics - `MetricsLoaderFn` for cluster config
/// such as standard and RRS parity.
pub(crate) fn loadClusterConfigMetrics(ctx: &Ctx, m: &mut MetricValues, c: &metricsCache) -> Result<()> {
    if let Ok(clusterDriveMetrics) = c.clusterDriveMetrics.Get().inspect_err(|err| metricsLogIf(ctx, Some(err), &[])) {
        m.Set(configStandardParity, clusterDriveMetrics.storageInfo.Backend.StandardSCParity as f64, &[]);
        m.Set(configRRSParity, clusterDriveMetrics.storageInfo.Backend.RRSCParity as f64, &[]);
    }

    Ok(())
}
