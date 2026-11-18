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

/// Sets the average of a CPU time the resource metrics keep; nothing when they have none.
fn set_average_cpu_metric(tele: &TeleState, metrics: &mut MetricValues, metric_name: impl Into<MetricName>, resource_name: &MetricName) {
    // metrics-resource.go runs a job to collect resource metrics including their Avg values and
    // stores them in resourceMetricsMap. We can use it to get the Avg values of CPU idle and IOWait.
    let _guard = tele.resource_metrics_map_mu.read();
    let resource_metrics = tele.resource_metrics_map.read();
    let average = resource_metrics.get(&CPU_SUBSYSTEM).and_then(|cpu| cpu.get(&get_resource_key(resource_name, &HashMap::new()))).map(|metric| metric.avg);
    if let Some(average) = average {
        metrics.set(metric_name, (average * 100.0).round() / 100.0, &[]);
    }
}

/// loadCPUMetrics - `MetricsLoaderFn` for system CPU metrics.
pub(crate) fn load_cpu_metrics(tele: &'static TeleState, _ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache) -> Result<()> {
    let cpu_metrics = cache.cpu_metrics.get_value().unwrap_or_default();

    if let Some(load_stat) = &cpu_metrics.load_stat {
        metrics.set(SYS_CPU_LOAD, load_stat.load1, &[]);
        let percent = load_stat.load1 * 100.0 / cpu_metrics.cpu_count as f64;
        metrics.set(SYS_CPU_LOAD_PERC, (percent * 100.0).round() / 100.0, &[]);
    }

    if let Some(times) = &cpu_metrics.times_stat {
        let total = times.user + times.system + times.idle + times.iowait + times.nice + times.steal;
        for (name, time) in [(SYS_CPU_USER, times.user), (SYS_CPU_SYSTEM, times.system), (SYS_CPU_NICE, times.nice), (SYS_CPU_STEAL, times.steal)] {
            metrics.set(name, (time / total * 100.0 * 100.0).round() / 100.0, &[]);
        }
    }

    set_average_cpu_metric(tele, metrics, SYS_CPU_AVG_IDLE, &CPU_IDLE);
    set_average_cpu_metric(tele, metrics, SYS_CPU_AVG_IO_WAIT, &CPU_IO_WAIT);
    Ok(())
}
