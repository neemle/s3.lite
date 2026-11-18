//! PORT OF go-src/cmd/metrics-v3-system-cpu.go (86 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub(crate) const SYS_CPU_AVG_IDLE: &str = "avg_idle";
pub(crate) const SYS_CPU_AVG_IO_WAIT: &str = "avg_iowait";
pub(crate) const SYS_CPU_LOAD: &str = "load";
pub(crate) const SYS_CPU_LOAD_PERC: &str = "load_perc";
pub(crate) const SYS_CPU_NICE: &str = "nice";
pub(crate) const SYS_CPU_STEAL: &str = "steal";
pub(crate) const SYS_CPU_SYSTEM: &str = "system";
pub(crate) const SYS_CPU_USER: &str = "user";

pub(crate) static SYS_CPU_AVG_IDLE_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(SYS_CPU_AVG_IDLE, "Average CPU idle time", &[]));
pub(crate) static SYS_CPU_AVG_IO_WAIT_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(SYS_CPU_AVG_IO_WAIT, "Average CPU IOWait time", &[]));
pub(crate) static SYS_CPU_LOAD_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(SYS_CPU_LOAD, "CPU load average 1min", &[]));
pub(crate) static SYS_CPU_LOAD_PERC_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(SYS_CPU_LOAD_PERC, "CPU load average 1min (percentage)", &[]));
pub(crate) static SYS_CPU_NICE_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(SYS_CPU_NICE, "CPU nice time", &[]));
pub(crate) static SYS_CPU_STEAL_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(SYS_CPU_STEAL, "CPU steal time", &[]));
pub(crate) static SYS_CPU_SYSTEM_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(SYS_CPU_SYSTEM, "CPU system time", &[]));
pub(crate) static SYS_CPU_USER_MD: LazyLock<MetricDescriptor> = LazyLock::new(|| new_gauge_md(SYS_CPU_USER, "CPU user time", &[]));

/// loadCPUMetrics - `MetricsLoaderFn` for system CPU metrics.
pub(crate) fn load_cpu_metrics(tele: &'static TeleState, _ctx: &Ctx, m: &mut MetricValues, c: &MetricsCache) -> Result<()> {
    let cpu_metrics = c.cpu_metrics.get_value().unwrap_or_default();

    if let Some(load_stat) = &cpu_metrics.load_stat {
        m.set(SYS_CPU_LOAD, load_stat.load1, &[]);
        let perc = load_stat.load1 * 100.0 / cpu_metrics.cpu_count as f64;
        m.set(SYS_CPU_LOAD_PERC, (perc * 100.0).round() / 100.0, &[]);
    }

    let ts = &cpu_metrics.times_stat;
    if let Some(ts) = ts {
        let tot = ts.user + ts.system + ts.idle + ts.iowait + ts.nice + ts.steal;
        let cpu_user_val = (ts.user / tot * 100.0 * 100.0).round() / 100.0;
        m.set(SYS_CPU_USER, cpu_user_val, &[]);
        let cpu_system_val = (ts.system / tot * 100.0 * 100.0).round() / 100.0;
        m.set(SYS_CPU_SYSTEM, cpu_system_val, &[]);
        let cpu_nice_val = (ts.nice / tot * 100.0 * 100.0).round() / 100.0;
        m.set(SYS_CPU_NICE, cpu_nice_val, &[]);
        let cpu_steal_val = (ts.steal / tot * 100.0 * 100.0).round() / 100.0;
        m.set(SYS_CPU_STEAL, cpu_steal_val, &[]);
    }

    // metrics-resource.go runs a job to collect resource metrics including their Avg values and
    // stores them in resourceMetricsMap. We can use it to get the Avg values of CPU idle and IOWait.
    let _g = tele.resource_metrics_map_mu.read();
    let rmm = tele.resource_metrics_map.read();
    let cpu_resource_metrics = rmm.get(&CPU_SUBSYSTEM);
    if let Some(cpu_resource_metrics) = cpu_resource_metrics {
        if let Some(cpu_idle_metric) = cpu_resource_metrics.get(&get_resource_key(&CPU_IDLE, &HashMap::new())) {
            let avg_val = (cpu_idle_metric.avg * 100.0).round() / 100.0;
            m.set(SYS_CPU_AVG_IDLE, avg_val, &[]);
        }
        if let Some(cpu_io_wait_metric) = cpu_resource_metrics.get(&get_resource_key(&CPU_IO_WAIT, &HashMap::new())) {
            let avg_val = (cpu_io_wait_metric.avg * 100.0).round() / 100.0;
            m.set(SYS_CPU_AVG_IO_WAIT, avg_val, &[]);
        }
    }
    Ok(())
}
