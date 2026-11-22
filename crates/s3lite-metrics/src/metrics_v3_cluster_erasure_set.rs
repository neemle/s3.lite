//! PORT OF go-src/cmd/metrics-v3-cluster-erasure-set.go (117 lines)
#![warn(unused_must_use)]

use s3lite_service_core::cmd::MetricDescriptor;
use s3lite_service_core::cmd::MetricValues;
use s3lite_service_core::cmd::MetricsCache;
use anyhow::Result;
use s3lite_service_core::cmd::new_gauge_md;
use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub(crate) const ERASURE_SET_OVERALL_WRITE_QUORUM: &str = "overall_write_quorum";
pub(crate) const ERASURE_SET_OVERALL_HEALTH: &str = "overall_health";
pub(crate) const ERASURE_SET_READ_QUORUM: &str = "read_quorum";
pub(crate) const ERASURE_SET_WRITE_QUORUM: &str = "write_quorum";
pub(crate) const ERASURE_SET_ONLINE_DRIVES_COUNT: &str = "online_drives_count";
pub(crate) const ERASURE_SET_HEALING_DRIVES_COUNT: &str = "healing_drives_count";
pub(crate) const ERASURE_SET_HEALTH: &str = "health";
pub(crate) const ERASURE_SET_READ_TOLERANCE: &str = "read_tolerance";
pub(crate) const ERASURE_SET_WRITE_TOLERANCE: &str = "write_tolerance";
pub(crate) const ERASURE_SET_READ_HEALTH: &str = "read_health";
pub(crate) const ERASURE_SET_WRITE_HEALTH: &str = "write_health";

pub(crate) const POOL_IDL: &str = "pool_id";
pub(crate) const SET_IDL: &str = "set_id";

pub(crate) static ERASURE_SET_OVERALL_WRITE_QUORUM_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(ERASURE_SET_OVERALL_WRITE_QUORUM, "Overall write quorum across pools and sets", &[])
});
pub(crate) static ERASURE_SET_OVERALL_HEALTH_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(ERASURE_SET_OVERALL_HEALTH, "Overall health across pools and sets (1=healthy, 0=unhealthy)", &[])
});
pub(crate) static ERASURE_SET_READ_QUORUM_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(ERASURE_SET_READ_QUORUM, "Read quorum for the erasure set in a pool", &[POOL_IDL, SET_IDL])
});
pub(crate) static ERASURE_SET_WRITE_QUORUM_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(ERASURE_SET_WRITE_QUORUM, "Write quorum for the erasure set in a pool", &[POOL_IDL, SET_IDL])
});
pub(crate) static ERASURE_SET_ONLINE_DRIVES_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(ERASURE_SET_ONLINE_DRIVES_COUNT, "Count of online drives in the erasure set in a pool", &[POOL_IDL, SET_IDL])
});
pub(crate) static ERASURE_SET_HEALING_DRIVES_COUNT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(ERASURE_SET_HEALING_DRIVES_COUNT, "Count of healing drives in the erasure set in a pool", &[POOL_IDL, SET_IDL])
});
pub(crate) static ERASURE_SET_HEALTH_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(
        ERASURE_SET_HEALTH,
        "Health of the erasure set in a pool (1=healthy, 0=unhealthy)",
        &[POOL_IDL, SET_IDL],
    )
});
pub(crate) static ERASURE_SET_READ_TOLERANCE_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(
        ERASURE_SET_READ_TOLERANCE,
        "No of drive failures that can be tolerated without disrupting read operations",
        &[POOL_IDL, SET_IDL],
    )
});
pub(crate) static ERASURE_SET_WRITE_TOLERANCE_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(
        ERASURE_SET_WRITE_TOLERANCE,
        "No of drive failures that can be tolerated without disrupting write operations",
        &[POOL_IDL, SET_IDL],
    )
});
pub(crate) static ERASURE_SET_READ_HEALTH_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(
        ERASURE_SET_READ_HEALTH,
        "Health of the erasure set in a pool for read operations (1=healthy, 0=unhealthy)",
        &[POOL_IDL, SET_IDL],
    )
});
pub(crate) static ERASURE_SET_WRITE_HEALTH_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| {
    new_gauge_md(
        ERASURE_SET_WRITE_HEALTH,
        "Health of the erasure set in a pool for write operations (1=healthy, 0=unhealthy)",
        &[POOL_IDL, SET_IDL],
    )
});

pub(crate) fn b2f(value: bool) -> f64 {
    if value {
        return 1.0;
    }
    0.0
}

/// loadClusterErasureSetMetrics - `MetricsLoaderFn` for cluster storage erasure
/// set metrics.
pub(crate) fn load_cluster_erasure_set_metrics(_ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache) -> Result<()> {
    let result = cache.eset_health_result.get_value().unwrap_or_default();

    metrics.set(ERASURE_SET_OVERALL_WRITE_QUORUM, result.write_quorum as f64, &[]);
    metrics.set(ERASURE_SET_OVERALL_HEALTH, b2f(result.healthy), &[]);

    for set_health in &result.es_health {
        let pool_lv = set_health.pool_id.to_string();
        let set_lv = set_health.set_id.to_string();
        let labels: Vec<&str> = vec![POOL_IDL, &pool_lv, SET_IDL, &set_lv];
        metrics.set(ERASURE_SET_READ_QUORUM, set_health.read_quorum as f64, &labels);
        metrics.set(ERASURE_SET_WRITE_QUORUM, set_health.write_quorum as f64, &labels);
        metrics.set(ERASURE_SET_ONLINE_DRIVES_COUNT, set_health.healthy_drives as f64, &labels);
        metrics.set(ERASURE_SET_HEALING_DRIVES_COUNT, set_health.healing_drives as f64, &labels);
        metrics.set(ERASURE_SET_HEALTH, b2f(set_health.healthy), &labels);

        let mut read_healthy = true;
        let read_tolerance = (set_health.healthy_drives as i64 - set_health.read_quorum as i64) as f64;
        if read_tolerance < 0.0 {
            read_healthy = false;
        }
        metrics.set(ERASURE_SET_READ_TOLERANCE, read_tolerance, &labels);
        metrics.set(ERASURE_SET_READ_HEALTH, b2f(read_healthy), &labels);

        let mut write_healthy = true;
        let write_tolerance = (set_health.healthy_drives as i64 + set_health.healing_drives as i64 - set_health.write_quorum as i64) as f64;
        if write_tolerance < 0.0 {
            write_healthy = false;
        }
        metrics.set(ERASURE_SET_WRITE_TOLERANCE, write_tolerance, &labels);
        metrics.set(ERASURE_SET_WRITE_HEALTH, b2f(write_healthy), &labels);
    }

    Ok(())
}
