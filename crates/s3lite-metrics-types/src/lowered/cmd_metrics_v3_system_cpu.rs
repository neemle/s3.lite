//! Items lowered out of `cmd/metrics_v3_system_cpu` so that the crates form a DAG (services split, phase A).

use crate::CPU_IDLE;
use crate::CPU_IO_WAIT;
use s3lite_service_core::cmd::CPU_SUBSYSTEM;
use std::collections::HashMap;
use s3lite_service_core::cmd::MetricName;
use crate::MetricValues;
use crate::MetricsCache;
use s3lite_service_core::cmd::Result;
use crate::get_resource_key;
use s3lite_ctx::Ctx;
use std::sync::LazyLock;

pub const SYS_CPU_AVG_IDLE: &str = "avg_idle";

pub const SYS_CPU_AVG_IO_WAIT: &str = "avg_iowait";

pub const SYS_CPU_LOAD: &str = "load";

pub const SYS_CPU_LOAD_PERC: &str = "load_perc";

pub const SYS_CPU_NICE: &str = "nice";

pub const SYS_CPU_STEAL: &str = "steal";

pub const SYS_CPU_SYSTEM: &str = "system";

pub const SYS_CPU_USER: &str = "user";

/// Sets the average of a CPU time the resource metrics keep; nothing when they have none.
pub fn set_average_cpu_metric(tele: &TeleState, metrics: &mut MetricValues, metric_name: impl Into<MetricName>, resource_name: &MetricName) {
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
pub fn load_cpu_metrics(tele: &'static TeleState, _ctx: &Ctx, metrics: &mut MetricValues, cache: &MetricsCache) -> Result<()> {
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
