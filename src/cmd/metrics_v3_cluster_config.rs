//! PORT OF go-src/cmd/metrics-v3-cluster-config.go (46 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::vendor::context::Context;
use std::sync::LazyLock;

pub const configRRSParity: &str = "rrs_parity";
pub const configStandardParity: &str = "standard_parity";

pub static configRRSParityMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(configRRSParity, "Reduced redundancy storage class parity", &[])
});
pub static configStandardParityMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(configStandardParity, "Standard storage class parity", &[])
});

/// loadClusterConfigMetrics - `MetricsLoaderFn` for cluster config
/// such as standard and RRS parity.
pub fn loadClusterConfigMetrics(ctx: &Context, m: &mut MetricValues, c: &metricsCache) -> Result<()> {
    match c.clusterDriveMetrics.Get() {
        Err(err) => {
            metricsLogIf(ctx, Some(&err), &[]);
        }
        Ok(clusterDriveMetrics) => {
            m.Set(configStandardParity, clusterDriveMetrics.storageInfo.Backend.StandardSCParity as f64, &[]);
            m.Set(configRRSParity, clusterDriveMetrics.storageInfo.Backend.RRSCParity as f64, &[]);
        }
    }

    Ok(())
}
