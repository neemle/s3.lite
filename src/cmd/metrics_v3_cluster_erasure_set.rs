//! PORT OF go-src/cmd/metrics-v3-cluster-erasure-set.go (117 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::vendor::context::Context;
use std::sync::LazyLock;

pub const erasureSetOverallWriteQuorum: &str = "overall_write_quorum";
pub const erasureSetOverallHealth: &str = "overall_health";
pub const erasureSetReadQuorum: &str = "read_quorum";
pub const erasureSetWriteQuorum: &str = "write_quorum";
pub const erasureSetOnlineDrivesCount: &str = "online_drives_count";
pub const erasureSetHealingDrivesCount: &str = "healing_drives_count";
pub const erasureSetHealth: &str = "health";
pub const erasureSetReadTolerance: &str = "read_tolerance";
pub const erasureSetWriteTolerance: &str = "write_tolerance";
pub const erasureSetReadHealth: &str = "read_health";
pub const erasureSetWriteHealth: &str = "write_health";

pub const poolIDL: &str = "pool_id";
pub const setIDL: &str = "set_id";

pub static erasureSetOverallWriteQuorumMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(erasureSetOverallWriteQuorum, "Overall write quorum across pools and sets", &[])
});
pub static erasureSetOverallHealthMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(erasureSetOverallHealth, "Overall health across pools and sets (1=healthy, 0=unhealthy)", &[])
});
pub static erasureSetReadQuorumMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(erasureSetReadQuorum, "Read quorum for the erasure set in a pool", &[poolIDL, setIDL])
});
pub static erasureSetWriteQuorumMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(erasureSetWriteQuorum, "Write quorum for the erasure set in a pool", &[poolIDL, setIDL])
});
pub static erasureSetOnlineDrivesCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(erasureSetOnlineDrivesCount, "Count of online drives in the erasure set in a pool", &[poolIDL, setIDL])
});
pub static erasureSetHealingDrivesCountMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(erasureSetHealingDrivesCount, "Count of healing drives in the erasure set in a pool", &[poolIDL, setIDL])
});
pub static erasureSetHealthMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(
        erasureSetHealth,
        "Health of the erasure set in a pool (1=healthy, 0=unhealthy)",
        &[poolIDL, setIDL],
    )
});
pub static erasureSetReadToleranceMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(
        erasureSetReadTolerance,
        "No of drive failures that can be tolerated without disrupting read operations",
        &[poolIDL, setIDL],
    )
});
pub static erasureSetWriteToleranceMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(
        erasureSetWriteTolerance,
        "No of drive failures that can be tolerated without disrupting write operations",
        &[poolIDL, setIDL],
    )
});
pub static erasureSetReadHealthMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(
        erasureSetReadHealth,
        "Health of the erasure set in a pool for read operations (1=healthy, 0=unhealthy)",
        &[poolIDL, setIDL],
    )
});
pub static erasureSetWriteHealthMD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    NewGaugeMD(
        erasureSetWriteHealth,
        "Health of the erasure set in a pool for write operations (1=healthy, 0=unhealthy)",
        &[poolIDL, setIDL],
    )
});

pub fn b2f(v: bool) -> f64 {
    if v {
        return 1.0;
    }
    0.0
}

/// loadClusterErasureSetMetrics - `MetricsLoaderFn` for cluster storage erasure
/// set metrics.
pub fn loadClusterErasureSetMetrics(ctx: &Context, m: &mut MetricValues, c: &metricsCache) -> Result<()> {
    let result = c.esetHealthResult.Get().unwrap_or_default();

    m.Set(erasureSetOverallWriteQuorum, result.WriteQuorum as f64, &[]);
    m.Set(erasureSetOverallHealth, b2f(result.Healthy), &[]);

    for h in &result.ESHealth {
        let poolLV = h.PoolID.to_string();
        let setLV = h.SetID.to_string();
        let labels: Vec<&str> = vec![poolIDL, &poolLV, setIDL, &setLV];
        m.Set(erasureSetReadQuorum, h.ReadQuorum as f64, &labels);
        m.Set(erasureSetWriteQuorum, h.WriteQuorum as f64, &labels);
        m.Set(erasureSetOnlineDrivesCount, h.HealthyDrives as f64, &labels);
        m.Set(erasureSetHealingDrivesCount, h.HealingDrives as f64, &labels);
        m.Set(erasureSetHealth, b2f(h.Healthy), &labels);

        let mut readHealthy = true;
        let readTolerance = (h.HealthyDrives as i64 - h.ReadQuorum as i64) as f64;
        if readTolerance < 0.0 {
            readHealthy = false;
        }
        m.Set(erasureSetReadTolerance, readTolerance, &labels);
        m.Set(erasureSetReadHealth, b2f(readHealthy), &labels);

        let mut writeHealthy = true;
        let writeTolerance = (h.HealthyDrives as i64 + h.HealingDrives as i64 - h.WriteQuorum as i64) as f64;
        if writeTolerance < 0.0 {
            writeHealthy = false;
        }
        m.Set(erasureSetWriteTolerance, writeTolerance, &labels);
        m.Set(erasureSetWriteHealth, b2f(writeHealthy), &labels);
    }

    Ok(())
}
