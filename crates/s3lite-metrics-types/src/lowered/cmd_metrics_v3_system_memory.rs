//! Items lowered out of `cmd/metrics_v3_system_memory` so that the crates form a DAG (services split, phase A).

use crate::MetricValues;
use crate::MetricsCache;
use s3lite_service_core::cmd::Result;
use s3lite_service_core::cmd::metrics_log_if;
use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub const MEM_TOTAL: &str = "total";

pub const MEM_USED: &str = "used";

pub const MEM_FREE: &str = "free";

pub const MEM_BUFFERS: &str = "buffers";

pub const MEM_CACHE: &str = "cache";

pub const MEM_USED_PERC: &str = "used_perc";

pub const MEM_SHARED: &str = "shared";

pub const MEM_AVAILABLE: &str = "available";

/// loadMemoryMetrics - `MetricsLoaderFn` for node memory metrics.
pub fn load_memory_metrics(ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache) -> Result<()> {
    let mem_metrics = match cache.memory_metrics.get_value() {
        Err(error) => {
            metrics_log_if(ctx, Some(&error), &[]);
            return Err(error);
        }
        Ok(memory) => memory,
    };

    metrics.set(MEM_TOTAL, mem_metrics.total as f64, &[]);
    metrics.set(MEM_USED, mem_metrics.used as f64, &[]);
    let used_perc = mem_metrics.used as f64 * 100.0 / mem_metrics.total as f64;
    metrics.set(MEM_USED_PERC, used_perc, &[]);
    metrics.set(MEM_FREE, mem_metrics.free as f64, &[]);
    metrics.set(MEM_BUFFERS, mem_metrics.buffers as f64, &[]);
    metrics.set(MEM_CACHE, mem_metrics.cache as f64, &[]);
    metrics.set(MEM_SHARED, mem_metrics.shared as f64, &[]);
    metrics.set(MEM_AVAILABLE, mem_metrics.available as f64, &[]);

    Ok(())
}
