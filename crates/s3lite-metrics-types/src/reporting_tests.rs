use crate::*;
use s3lite_admin_types::TRACE_SCANNER;
use s3lite_bucket_rules::internal::bucket::lifecycle::DELETE_ACTION;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::{cachevalue, pubsub};
use s3lite_time::Timestamp;
use s3lite_types::reloc::usage_cache::{CurrentScannerCycle, TierStats};
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering::SeqCst;
use std::time::Duration;

#[tokio::test]
async fn scanner_report_separates_lifetime_counts_from_recent_timings_and_traces() {
    use ScannerMetric::*;

    let mut host = s3lite_host_ports::HostBed::new();
    host.node.local_node_name = "scanner-node".into();
    let scanner = ScannerMetrics::default();
    let traces = pubsub::new::<s3lite_admin_types::TraceInfo, s3lite_admin_types::TraceType>(8);
    let initial = scanner.report(host.ports());
    assert!(initial.life_time_ops.is_empty());
    assert!(initial.last_minute.ilm.is_empty());
    let silent_scan = scanner.log(host.ports(), &traces, ScannerMetricScanCycle, &[]);
    silent_scan(HashMap::new());

    let (sender, mut received) = tokio::sync::mpsc::channel(2);
    let done = tokio_util::sync::CancellationToken::new();
    traces.subscribe(TRACE_SCANNER, sender, done.clone(), None).unwrap();
    let metadata_read = scanner.log(host.ports(), &traces, ScannerMetricReadMetadata, &["photos/archive/a.jpg"]);
    metadata_read(HashMap::new());
    let folder_scan = scanner.log(host.ports(), &traces, ScannerMetricScanFolder, &["/drive-2", "photos/archive"]);
    folder_scan(HashMap::from([("objects".into(), "12".into())]));
    let (_, finish) = scanner.current_path_updater("drive-2", "photos/archive");
    scanner.time(ScannerMetricCheckReplication)();
    scanner.time_n(ScannerMetricILM)(6);
    scanner.time_size(ScannerMetricHealAbandonedVersion)(2048);
    scanner.inc_time(ScannerMetricSaveUsage, Duration::from_millis(3));
    scanner.time_ilm(DELETE_ACTION)(2);
    let cycle = CurrentScannerCycle {
        current: 11, next: 12, started: Timestamp::from_secs_nanos(1_700_000_000, 0),
        cycle_completed: vec![Timestamp::from_secs_nanos(1_699_999_000, 0)],
    };
    scanner.set_cycle(Some(&cycle));

    let trace = received.try_recv().unwrap();
    assert_eq!(trace.node_name, "scanner-node");
    assert_eq!(trace.path, "/drive-2 photos/archive");
    assert_eq!(trace.custom["objects"], "12");
    assert!(received.try_recv().is_err());
    assert_eq!(scanner.last_minute(ScannerMetricScanFolder).n, 0);
    let report = scanner.report(host.ports());
    assert_eq!(report.current_cycle, 11);
    assert_eq!(report.current_started, cycle.started);
    assert_eq!(report.cycles_completed_at, cycle.cycle_completed);
    assert_eq!(report.active_paths, ["scanner-node/drive-2/photos/archive"]);
    assert_eq!(report.life_time_ops["ScanFolder"], 1);
    assert_eq!(report.life_time_ops["ILM"], 6);
    assert_eq!(report.last_minute.actions["CheckReplication"].count, 1);
    assert_eq!(report.last_minute.actions["ReadMetadata"].count, 1);
    assert_eq!(report.last_minute.actions["HealAbandonedVersion"].bytes, 2048);
    assert_eq!(report.last_minute.actions["SaveUsage"].acc_time, 3_000_000);
    assert_eq!(report.life_time_ilm["DeleteAction"], 2);
    assert_eq!(report.last_minute.ilm["DeleteAction"].count, 1);
    finish();
    done.cancel();
}

#[test]
fn trace_only_scanner_operations_keep_counts_without_polluting_recent_latencies() {
    use ScannerMetric::*;

    let scanner = ScannerMetrics::default();
    scanner.time(ScannerMetricScanBucketDrive)();
    scanner.time_n(ScannerMetricScanFolder)(8);
    scanner.time_size(ScannerMetricCompactFolder)(4096);
    assert_eq!(scanner.life_time_operations(), HashMap::from([
        ("ScanBucketDrive".into(), 1), ("ScanFolder".into(), 8), ("CompactFolder".into(), 1),
    ]));
    assert!(scanner.last_minute_operations().is_empty());
}

#[test]
fn speed_test_measures_only_bytes_between_the_final_connect_and_first_disconnect() {
    let meter = NetPerfRX::default();
    meter.open_connection();
    meter.rx.fetch_add(384, SeqCst);
    meter.open_connection();
    assert_eq!(meter.active_connections(), 2);
    assert_eq!(meter.rx.load(SeqCst), 0);
    meter.rx.fetch_add(6144, SeqCst);
    meter.disconnect();
    let first = meter.sample();
    assert_eq!(first.0, 6144.0);
    assert!(first.1 >= chrono::Duration::zero());
    meter.rx.fetch_add(512, SeqCst);
    meter.disconnect();
    assert_eq!(meter.active_connections(), 0);
    assert_eq!(meter.sample(), first);
}

#[test]
fn a_tier_refresh_uses_now_and_replaces_stats_outside_the_last_day() {
    let mut stats = LastDayTierStats::default();
    stats.updated_at = Timestamp::from_secs_nanos(1_700_000_000, 0);
    stats.bins[0].total_size = 3000;
    stats.forward_to(Timestamp::default());
    assert!(stats.updated_at > Timestamp::from_secs_nanos(1_700_000_000, 0));
    stats.add_stats(TierStats { total_size: 100, num_versions: 3, num_objects: 2 });
    stats.add_stats(TierStats { total_size: 200, num_versions: 2, num_objects: 1 });
    assert_eq!(stats.bins.iter().map(|hour| hour.total_size).sum::<u64>(), 300);
    assert_eq!(stats.bins.iter().map(|hour| hour.num_versions).sum::<i64>(), 5);
    assert_eq!(stats.bins.iter().map(|hour| hour.num_objects).sum::<i64>(), 3);
}

struct Dependencies(bool);

impl MetricsDependencies for Dependencies {
    fn dependencies_are_up(&self, options: &MetricsGroupOpts) -> bool {
        options.depend_global_object_api && self.0
    }
}

#[tokio::test]
async fn the_same_v2_collector_waits_for_its_object_layer_dependency() {
    static STARTING: Dependencies = Dependencies(false);
    static READY: Dependencies = Dependencies(true);
    async fn load(_: Ctx) -> Vec<MetricV2> {
        vec![MetricV2::of(MetricDescription { name: "objects".into(), ..Default::default() }, 23.0)]
    }
    for (dependencies, expected) in [(&STARTING, None), (&READY, Some(23.0))] {
        let mut group = MetricsGroupV2 {
            cache_interval: Duration::from_secs(30),
            metrics_group_opts: MetricsGroupOpts { depend_global_object_api: true, ..Default::default() },
            ..Default::default()
        };
        group.register_read(dependencies, load);
        assert_eq!(group.get_value().await.first().map(|metric| metric.value), expected);
    }
}

fn collector_cache() -> Arc<MetricsCache> {
    Arc::new(MetricsCache {
        data_usage_info: cachevalue::new(), eset_health_result: cachevalue::new(), drive_metrics: cachevalue::new(),
        memory_metrics: cachevalue::new(), cpu_metrics: cachevalue::new(), cluster_drive_metrics: cachevalue::new(),
        nodes_up_down: cachevalue::new(),
    })
}

#[test]
fn prometheus_collect_builds_metric_families_and_surfaces_loader_failure() {
    use s3lite_promkit::Collector;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    let descriptor = MetricDescriptor { name: "bytes".into(), help: "Bytes received".into(), type_: MetricType::Gauge, ..Default::default() };
    let loader = Loader::Plain(Arc::new(|_, values, _| {
        values.set("bytes", 600.0, &[]);
        Ok(())
    }));
    let mut group = MetricsGroup::new(CollectorPath("/network"), vec![descriptor.clone()], loader);
    group.set_cache(collector_cache());
    let exported = Collector::collect(&group);
    assert_eq!(exported.len(), 1);
    assert_eq!(exported[0].name(), "s3lite_network_bytes");

    let loader = Loader::Plain(Arc::new(|_, _, _| Err(anyhow::anyhow!("the data-usage backend disappeared"))));
    let mut failing = MetricsGroup::new(CollectorPath("/network"), vec![descriptor], loader);
    failing.set_cache(collector_cache());
    assert!(catch_unwind(AssertUnwindSafe(|| Collector::collect(&failing))).is_err());
}

#[test]
fn a_bucket_collection_loads_metrics_only_for_the_locked_bucket_selection() {
    let descriptor = MetricDescriptor {
        name: "objects".into(), help: "Objects in the selected buckets".into(), type_: MetricType::Gauge,
        variable_labels: vec!["bucket".into()], ..Default::default()
    };
    let loader = Loader::Bucket(Arc::new(|_, values, _, buckets| {
        for bucket in buckets {
            values.set("objects", 9.0, &["bucket", bucket]);
        }
        Ok(())
    }));
    let mut group = MetricsGroup::new(CollectorPath("/bucket/usage"), vec![descriptor], loader);
    group.set_cache(collector_cache());
    let unlock = group.lock_and_set_buckets(vec!["photos".into()]);
    let samples = group.collect_samples();
    assert_eq!(samples.len(), 1);
    assert_eq!(samples[0].value, 9.0);
    assert_eq!(samples[0].labels, [("bucket".into(), "photos".into())]);
    unlock();
}
