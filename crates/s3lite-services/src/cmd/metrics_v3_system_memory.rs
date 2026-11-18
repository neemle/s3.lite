//! PORT OF go-src/cmd/metrics-v3-system-memory.go (65 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub(crate) const MEM_TOTAL: &str = "total";
pub(crate) const MEM_USED: &str = "used";
pub(crate) const MEM_FREE: &str = "free";
pub(crate) const MEM_BUFFERS: &str = "buffers";
pub(crate) const MEM_CACHE: &str = "cache";
pub(crate) const MEM_USED_PERC: &str = "used_perc";
pub(crate) const MEM_SHARED: &str = "shared";
pub(crate) const MEM_AVAILABLE: &str = "available";

pub(crate) static MEM_TOTAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(MEM_TOTAL, "Total memory on the node", &[]));
pub(crate) static MEM_USED_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(MEM_USED, "Used memory on the node", &[]));
pub(crate) static MEM_USED_PERC_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(MEM_USED_PERC, "Used memory percentage on the node", &[]));
pub(crate) static MEM_FREE_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(MEM_FREE, "Free memory on the node", &[]));
pub(crate) static MEM_BUFFERS_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(MEM_BUFFERS, "Buffers memory on the node", &[]));
pub(crate) static MEM_CACHE_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(MEM_CACHE, "Cache memory on the node", &[]));
pub(crate) static MEM_SHARED_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(MEM_SHARED, "Shared memory on the node", &[]));
pub(crate) static MEM_AVAILABLE_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(MEM_AVAILABLE, "Available memory on the node", &[]));

/// loadMemoryMetrics - `MetricsLoaderFn` for node memory metrics.
pub(crate) fn load_memory_metrics(ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache) -> Result<()> {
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
