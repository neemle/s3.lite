//! PORT OF go-src/cmd/metrics-v3-system-cpu.go (86 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub const sysCPUAvgIdle: &str = "avg_idle";
pub const sysCPUAvgIOWait: &str = "avg_iowait";
pub const sysCPULoad: &str = "load";
pub const sysCPULoadPerc: &str = "load_perc";
pub const sysCPUNice: &str = "nice";
pub const sysCPUSteal: &str = "steal";
pub const sysCPUSystem: &str = "system";
pub const sysCPUUser: &str = "user";

pub static sysCPUAvgIdleMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(sysCPUAvgIdle, "Average CPU idle time", &[]));
pub static sysCPUAvgIOWaitMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(sysCPUAvgIOWait, "Average CPU IOWait time", &[]));
pub static sysCPULoadMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(sysCPULoad, "CPU load average 1min", &[]));
pub static sysCPULoadPercMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(sysCPULoadPerc, "CPU load average 1min (percentage)", &[]));
pub static sysCPUNiceMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(sysCPUNice, "CPU nice time", &[]));
pub static sysCPUStealMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(sysCPUSteal, "CPU steal time", &[]));
pub static sysCPUSystemMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(sysCPUSystem, "CPU system time", &[]));
pub static sysCPUUserMD: LazyLock<MetricDescriptor> = LazyLock::new(|| NewGaugeMD(sysCPUUser, "CPU user time", &[]));

/// loadCPUMetrics - `MetricsLoaderFn` for system CPU metrics.
pub fn loadCPUMetrics(tele: &'static TeleState, ctx: &Ctx, m: &mut MetricValues, c: &metricsCache) -> Result<()> {
    let cpuMetrics = c.cpuMetrics.Get().unwrap_or_default();

    if let Some(LoadStat) = &cpuMetrics.LoadStat {
        m.Set(sysCPULoad, LoadStat.Load1, &[]);
        let perc = LoadStat.Load1 * 100.0 / cpuMetrics.CPUCount as f64;
        m.Set(sysCPULoadPerc, (perc * 100.0).round() / 100.0, &[]);
    }

    let ts = &cpuMetrics.TimesStat;
    if let Some(ts) = ts {
        let tot = ts.User + ts.System + ts.Idle + ts.Iowait + ts.Nice + ts.Steal;
        let cpuUserVal = (ts.User / tot * 100.0 * 100.0).round() / 100.0;
        m.Set(sysCPUUser, cpuUserVal, &[]);
        let cpuSystemVal = (ts.System / tot * 100.0 * 100.0).round() / 100.0;
        m.Set(sysCPUSystem, cpuSystemVal, &[]);
        let cpuNiceVal = (ts.Nice / tot * 100.0 * 100.0).round() / 100.0;
        m.Set(sysCPUNice, cpuNiceVal, &[]);
        let cpuStealVal = (ts.Steal / tot * 100.0 * 100.0).round() / 100.0;
        m.Set(sysCPUSteal, cpuStealVal, &[]);
    }

    // metrics-resource.go runs a job to collect resource metrics including their Avg values and
    // stores them in resourceMetricsMap. We can use it to get the Avg values of CPU idle and IOWait.
    let _g = tele.resource_metrics_map_mu.read();
    let rmm = tele.resource_metrics_map.read();
    let cpuResourceMetrics = rmm.get(&cpuSubsystem);
    if let Some(cpuResourceMetrics) = cpuResourceMetrics {
        if let Some(cpuIdleMetric) = cpuResourceMetrics.get(&getResourceKey(&cpuIdle, &HashMap::new())) {
            let avgVal = (cpuIdleMetric.Avg * 100.0).round() / 100.0;
            m.Set(sysCPUAvgIdle, avgVal, &[]);
        }
        if let Some(cpuIOWaitMetric) = cpuResourceMetrics.get(&getResourceKey(&cpuIOWait, &HashMap::new())) {
            let avgVal = (cpuIOWaitMetric.Avg * 100.0).round() / 100.0;
            m.Set(sysCPUAvgIOWait, avgVal, &[]);
        }
    }
    Ok(())
}
