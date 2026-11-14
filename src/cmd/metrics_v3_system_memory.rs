//! PORT OF go-src/cmd/metrics-v3-system-memory.go (65 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::vendor::context::Context;
use std::sync::LazyLock;

pub const memTotal: &str = "total";
pub const memUsed: &str = "used";
pub const memFree: &str = "free";
pub const memBuffers: &str = "buffers";
pub const memCache: &str = "cache";
pub const memUsedPerc: &str = "used_perc";
pub const memShared: &str = "shared";
pub const memAvailable: &str = "available";

pub static memTotalMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(memTotal, "Total memory on the node", &[]));
pub static memUsedMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(memUsed, "Used memory on the node", &[]));
pub static memUsedPercMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(memUsedPerc, "Used memory percentage on the node", &[]));
pub static memFreeMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(memFree, "Free memory on the node", &[]));
pub static memBuffersMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(memBuffers, "Buffers memory on the node", &[]));
pub static memCacheMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(memCache, "Cache memory on the node", &[]));
pub static memSharedMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(memShared, "Shared memory on the node", &[]));
pub static memAvailableMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(memAvailable, "Available memory on the node", &[]));

/// loadMemoryMetrics - `MetricsLoaderFn` for node memory metrics.
pub fn loadMemoryMetrics(ctx: &Context, m: &mut MetricValues, c: &metricsCache) -> Result<()> {
    let memMetrics = match c.memoryMetrics.Get() {
        Err(err) => {
            metricsLogIf(ctx, Some(&err), &[]);
            return Err(err);
        }
        Ok(v) => v,
    };

    m.Set(memTotal, memMetrics.Total as f64, &[]);
    m.Set(memUsed, memMetrics.Used as f64, &[]);
    let usedPerc = memMetrics.Used as f64 * 100.0 / memMetrics.Total as f64;
    m.Set(memUsedPerc, usedPerc, &[]);
    m.Set(memFree, memMetrics.Free as f64, &[]);
    m.Set(memBuffers, memMetrics.Buffers as f64, &[]);
    m.Set(memCache, memMetrics.Cache as f64, &[]);
    m.Set(memShared, memMetrics.Shared as f64, &[]);
    m.Set(memAvailable, memMetrics.Available as f64, &[]);

    Ok(())
}
