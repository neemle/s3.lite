use super::*;
use crate::admin_types::{AvgStat, CPUMetrics, MemInfo, TimesStat};
use crate::cmd::{
    AppState, CPU_IDLE, CPU_IO_WAIT, CPU_SUBSYSTEM, MetricDescriptor, MetricName, MetricValues, MetricsCache,
};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::cachevalue;
use s3lite_metrics_types::ResourceMetric;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

fn cache(cpu: CPUMetrics, memory: anyhow::Result<MemInfo>) -> MetricsCache {
    let storage_failure = memory.as_ref().err().map(ToString::to_string);
    let memory = memory.unwrap_or_default();
    MetricsCache {
        cpu_metrics: cachevalue::new_from_func(
            Duration::from_secs(60),
            Default::default(),
            Arc::new(move || Ok(cpu.clone())),
        ),
        memory_metrics: cachevalue::new_from_func(
            Duration::from_secs(60),
            Default::default(),
            Arc::new(move || {
                if let Some(message) = &storage_failure {
                    return Err(anyhow::anyhow!("{message}"));
                }
                Ok(memory.clone())
            }),
        ),
        data_usage_info: cachevalue::new(),
        eset_health_result: cachevalue::new(),
        drive_metrics: cachevalue::new(),
        cluster_drive_metrics: cachevalue::new(),
        nodes_up_down: cachevalue::new(),
    }
}

fn values(names: &[&'static str]) -> MetricValues {
    MetricValues {
        descriptors: names
            .iter()
            .map(|&name| (MetricName::from(name), MetricDescriptor::default()))
            .collect(),
        ..Default::default()
    }
}

#[test]
fn cpu_reports_scale_load_by_the_cpu_count_and_compute_time_percentages() {
    let app = Box::leak(Box::new(AppState::new()));
    let mut reported = values(&[
        SYS_CPU_LOAD,
        SYS_CPU_LOAD_PERC,
        SYS_CPU_USER,
        SYS_CPU_SYSTEM,
        SYS_CPU_NICE,
        SYS_CPU_STEAL,
        SYS_CPU_AVG_IDLE,
        SYS_CPU_AVG_IO_WAIT,
    ]);
    let ctx = Ctx::background();
    load_cpu_metrics(
        &app.tele,
        &ctx,
        &mut reported,
        &cache(CPUMetrics::default(), Ok(MemInfo::default())),
    )
    .unwrap();
    assert!(reported.values.is_empty());

    let averages = [(CPU_IDLE, 52.738), (CPU_IO_WAIT, 1.123)]
        .into_iter()
        .map(|(name, avg)| {
            (
                get_resource_key(&name, &HashMap::new()),
                ResourceMetric {
                    name,
                    avg,
                    ..Default::default()
                },
            )
        })
        .collect();
    app.tele.resource_metrics_map.write().insert(CPU_SUBSYSTEM, averages);
    let sample = CPUMetrics {
        cpu_count: 4,
        load_stat: Some(AvgStat {
            load1: 1.5,
            ..Default::default()
        }),
        times_stat: Some(TimesStat {
            user: 25.0,
            system: 20.0,
            idle: 42.0,
            iowait: 8.0,
            nice: 3.0,
            steal: 2.0,
            ..Default::default()
        }),
        ..Default::default()
    };
    load_cpu_metrics(&app.tele, &ctx, &mut reported, &cache(sample, Ok(MemInfo::default()))).unwrap();
    for (name, expected) in [
        (SYS_CPU_LOAD, 1.5),
        (SYS_CPU_LOAD_PERC, 37.5),
        (SYS_CPU_USER, 25.0),
        (SYS_CPU_SYSTEM, 20.0),
        (SYS_CPU_NICE, 3.0),
        (SYS_CPU_STEAL, 2.0),
        (SYS_CPU_AVG_IDLE, 52.74),
        (SYS_CPU_AVG_IO_WAIT, 1.12),
    ] {
        assert_eq!(reported.values[name][0].value, expected, "{name}");
    }
}

#[test]
fn memory_reports_expose_the_cached_byte_counts_and_propagate_a_collector_failure() {
    let mut reported = values(&[
        MEM_TOTAL,
        MEM_USED,
        MEM_USED_PERC,
        MEM_FREE,
        MEM_BUFFERS,
        MEM_CACHE,
        MEM_SHARED,
        MEM_AVAILABLE,
    ]);
    let ctx = Ctx::background();
    let failed = cache(
        CPUMetrics::default(),
        Err(anyhow::anyhow!("memory collector unavailable")),
    );
    let error = load_memory_metrics(&ctx, &mut reported, &failed).unwrap_err();
    assert_eq!(error.to_string(), "memory collector unavailable");
    assert!(reported.values.is_empty());

    let memory = MemInfo {
        total: 4096,
        used: 1536,
        free: 1024,
        buffers: 128,
        cache: 256,
        shared: 64,
        available: 2048,
        ..Default::default()
    };
    load_memory_metrics(&ctx, &mut reported, &cache(CPUMetrics::default(), Ok(memory))).unwrap();
    for (name, expected) in [
        (MEM_TOTAL, 4096.0),
        (MEM_USED, 1536.0),
        (MEM_USED_PERC, 37.5),
        (MEM_FREE, 1024.0),
        (MEM_BUFFERS, 128.0),
        (MEM_CACHE, 256.0),
        (MEM_SHARED, 64.0),
        (MEM_AVAILABLE, 2048.0),
    ] {
        assert_eq!(reported.values[name][0].value, expected, "{name}");
    }
}
