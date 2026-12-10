use super::*;

fn assert_panics_with(f: impl FnOnce(), fragment: &str) {
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).expect_err("input must be rejected");
    let message = panic.downcast_ref::<String>().map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .expect("a textual assertion error");
    assert!(message.contains(fragment), "{message}");
}

#[test]
fn metrics_reject_unknown_descriptors_and_malformed_labels_before_recording() {
    use crate::{Loader, MetricsGroup};
    use std::sync::Arc;

    let loader = || Loader::Plain(Arc::new(|_, _, _| panic!("invalid groups must not load values")));
    assert_panics_with(
        || drop(MetricsGroup::new(CollectorPath("/buckets"), vec![], loader())),
        "Descriptors must be set",
    );
    let descriptor = MetricDescriptor {
        name: "count".into(),
        variable_labels: vec!["bucket".into()],
        ..Default::default()
    };
    let mut group = MetricsGroup::new(CollectorPath("/buckets"), vec![descriptor.clone()], loader());
    assert_panics_with(|| group.add_extra_labels(&["cluster"]), "ordered list of name value pairs");
    assert!(group.extra_labels.is_empty());
    assert_panics_with(|| drop(group.collect_samples()), "metrics cache not set");
    assert!(CollectorPath("/buckets").is_descendant_of("/buckets"));
    assert!(!CollectorPath("/buckets").is_descendant_of("/buckets/usage"));
    assert!(CollectorPath("/buckets/usage").is_descendant_of("/buckets/"));

    let mut values = new_metric_values(HashMap::from([("count".into(), descriptor)]));
    assert_panics_with(|| values.set("missing", 1.0, &[]), "metric has no description: missing");
    assert_panics_with(|| values.set("count", 1.0, &["bucket"]), "ordered key-value pairs");
    assert_panics_with(|| values.set("count", 1.0, &["node", "local"]), "invalid label: node");
    assert_panics_with(|| values.set("count", 1.0, &[]), "not all labels were given values");
    assert!(values.values.is_empty());
}

#[test]
fn histogram_samples_rename_labels_and_omit_empty_buckets() {
    let descriptor = MetricDescriptor {
        name: "latency".into(),
        variable_labels: vec!["operation".into(), "upper".into()],
        ..Default::default()
    };
    let mut values = new_metric_values(HashMap::from([("latency".into(), descriptor)]));
    let histogram = s3lite_promkit::HistogramVec::new(
        s3lite_promkit::HistogramOpts::new("requests", "Requests").buckets(vec![0.1, 1.0]),
        &["api"],
    ).unwrap();
    histogram.with_label_values(&["GET"]).observe(0.5);
    let renamed = HashMap::from([("api".into(), "operation".into()), ("le".into(), "upper".into())]);
    let selection = HistogramSelection { rename_labels: &renamed, bucket_filter: &[], extra_labels: &[] };
    assert_panics_with(|| values.set_histogram("missing", &histogram, &selection), "metric has no description: missing");
    values.set_histogram("latency", &histogram, &selection);
    let samples = &values.values["latency"];
    assert_eq!(samples.len(), 2);
    assert!(samples.iter().all(|sample| sample.labels["operation"] == "GET" && sample.value == 1.0));
    assert_eq!(samples.iter().map(|sample| sample.labels["upper"].as_str()).collect::<Vec<_>>(), ["1.000", "+Inf"]);
}

#[tokio::test]
async fn v2_metrics_skip_unavailable_dependencies_and_return_independent_cached_samples() {
    use crate::{MetricDescription, MetricV2, MetricsDependencies, MetricsGroupOpts, MetricsGroupV2};
    use s3lite_kernel::domain::kernel::cachevalue;
    use std::sync::Arc;
    use std::time::Duration;

    struct Unavailable;
    impl MetricsDependencies for Unavailable {
        fn dependencies_are_up(&self, options: &MetricsGroupOpts) -> bool {
            assert!(options.depend_global_object_api);
            false
        }
    }
    static UNAVAILABLE: Unavailable = Unavailable;
    let mut blocked = MetricsGroupV2 {
        cache_interval: Duration::from_secs(3600),
        metrics_group_opts: MetricsGroupOpts { depend_global_object_api: true, ..Default::default() },
        ..Default::default()
    };
    blocked.register_read(&UNAVAILABLE, |_| async { panic!("unavailable services must not be read") });
    assert!(blocked.get_value().await.is_empty());

    let description = MetricDescription { name: "latency".into(), ..Default::default() };
    let mut latency = MetricV2::histogram(description, "le", HashMap::from([("1.000".into(), 2)]))
        .labelled([("operation", "get".into())]);
    latency.static_labels.insert("zone".into(), "local".into());
    let count = MetricV2::of(MetricDescription { name: "requests".into(), ..Default::default() }, 17.0);
    let group = MetricsGroupV2 {
        metrics_cache: Some(cachevalue::new_from_func(
            Duration::from_secs(3600),
            cachevalue::Opts::default(),
            Arc::new(move || Ok(vec![latency.clone(), count.clone()])),
        )),
        ..Default::default()
    };
    let mut samples = group.get_value().await;
    assert_eq!(samples[0].histogram_bucket_label, "le");
    assert_eq!(samples[1].value, 17.0);
    samples[0].static_labels.clear();
    samples[0].variable_labels.clear();
    samples[0].histogram.clear();
    let cached = group.get_value().await;
    assert_eq!(cached[0].static_labels["zone"], "local");
    assert_eq!(cached[0].variable_labels["operation"], "get");
    assert_eq!(cached[0].histogram["1.000"], 2);
}

#[test]
fn scanner_tracks_paths_and_copies_cycle_state_between_updates() {
    use crate::ScannerMetrics;
    use s3lite_time::Timestamp;
    use s3lite_types::reloc::usage_cache::CurrentScannerCycle;

    let mut bed = s3lite_host_ports::HostBed::new();
    bed.node.local_node_name = "node".to_string();
    let metrics = ScannerMetrics::default();
    let (update_alpha, finish_alpha) = metrics.current_path_updater("drive-a", "first/key");
    let (_, finish_beta) = metrics.current_path_updater("drive-b", "second/key");
    assert_eq!(metrics.active_drives(), 2);
    update_alpha("moved/key");
    let mut paths = metrics.get_current_paths(bed.ports());
    paths.sort();
    assert_eq!(paths, ["node/drive-a/moved/key", "node/drive-b/second/key"]);
    finish_alpha();
    assert_eq!(metrics.active_drives(), 1);
    assert_eq!(metrics.get_current_paths(bed.ports()), ["node/drive-b/second/key"]);
    finish_beta();
    assert!(metrics.get_current_paths(bed.ports()).is_empty());

    assert!(metrics.get_cycle().is_none());
    let mut cycle = CurrentScannerCycle {
        current: 3,
        next: 4,
        started: Timestamp::from_secs_nanos(1000, 0),
        cycle_completed: vec![Timestamp::from_secs_nanos(999, 0)],
    };
    metrics.set_cycle(Some(&cycle));
    cycle.current = 5;
    cycle.cycle_completed.clear();
    let mut snapshot = metrics.get_cycle().unwrap();
    assert_eq!((snapshot.current, snapshot.next), (3, 4));
    assert_eq!(snapshot.started, Timestamp::from_secs_nanos(1000, 0));
    assert_eq!(snapshot.cycle_completed, [Timestamp::from_secs_nanos(999, 0)]);
    snapshot.current = 6;
    assert_eq!(metrics.get_cycle().unwrap().current, 3);
    metrics.set_cycle(None);
    assert!(metrics.get_cycle().is_none());
}

#[test]
fn scanner_counters_filter_unused_operations_and_invalid_actions() {
    use crate::{ScannerMetric::*, ScannerMetrics};
    use s3lite_bucket_rules::internal::bucket::lifecycle;
    use std::sync::atomic::Ordering::SeqCst;
    use std::time::{Duration, UNIX_EPOCH};

    let metrics = ScannerMetrics::default();
    metrics.operations[ScannerMetricReadMetadata as usize].store(7, SeqCst);
    metrics.inc_time(ScannerMetricScanCycle, Duration::from_millis(5));
    assert_eq!(metrics.lifetime(ScannerMetricReadMetadata), 7);
    assert_eq!(metrics.lifetime(ScannerMetricScanCycle), 1);
    assert_eq!(metrics.lifetime(ScannerMetricLast), 0);
    assert_eq!(metrics.last_minute(ScannerMetricScanCycle).n, 0);
    assert_eq!(metrics.life_time_operations(), HashMap::from([("ReadMetadata".to_string(), 7), ("ScanCycle".to_string(), 1)]));

    let delete = lifecycle::DELETE_ACTION;
    metrics.actions[delete.0 as usize].store(4, SeqCst);
    metrics.time_ilm(lifecycle::NONE_ACTION)(3);
    metrics.time_ilm(lifecycle::ACTION_COUNT)(3);
    assert_eq!(metrics.lifetime_actions(delete), 4);
    assert_eq!(metrics.lifetime_actions(lifecycle::NONE_ACTION), 0);
    assert_eq!(metrics.lifetime_actions(lifecycle::ACTION_COUNT), 0);
    assert_eq!(metrics.last_minute_actions(lifecycle::ACTION_COUNT).n, 0);
    assert_eq!(metrics.last_minute_actions(lifecycle::NONE_ACTION).n, 0);
    assert_eq!(metrics.life_time_lifecycle_actions(), HashMap::from([("DeleteAction".to_string(), 4)]));

    let duration = Duration::from_millis(5);
    let started = UNIX_EPOCH + Duration::from_secs(1000);
    let trace = crate::scanner_trace(ScannerMetricReadMetadata, started, duration, "bucket/object", HashMap::from([("phase".into(), "read".into())]));
    assert_eq!(ScannerMetricReadMetadata.to_string(), "ReadMetadata");
    assert_eq!(trace.trace_type, s3lite_admin_types::TRACE_SCANNER);
    assert_eq!(trace.func_name, "scanner.ReadMetadata");
    assert_eq!(trace.time, s3lite_time::Timestamp::from(started));
    assert_eq!(trace.duration, duration);
    assert_eq!(trace.path, "bucket/object");
    assert_eq!(trace.custom["phase"], "read");
}

#[test]
fn netperf_preserves_the_first_sample_through_later_disconnects() {
    use crate::NetPerfRX;
    use s3lite_time::Timestamp;
    use std::sync::atomic::Ordering::SeqCst;

    let rx = NetPerfRX::default();
    rx.rx.store(4096, SeqCst);
    rx.rx_sample.store(2048, SeqCst);
    rx.active_connections.store(2, SeqCst);
    *rx.last_to_connect.lock() = Timestamp::from_secs_nanos(100, 250_000_000);
    *rx.first_to_disconnect.lock() = Timestamp::from_secs_nanos(102, 750_000_000);
    rx.disconnect();
    assert_eq!(rx.active_connections(), 1);
    assert_eq!(rx.sample(), (2048.0, chrono::Duration::milliseconds(2500)));
    assert_eq!(rx.rx.load(SeqCst), 4096);

    rx.reset();
    assert_eq!(rx.active_connections(), 1);
    assert_eq!(rx.rx.load(SeqCst), 0);
    assert_eq!(rx.sample(), (0.0, chrono::Duration::zero()));
    assert_eq!(*rx.last_to_connect.lock(), Timestamp::default());
    assert_eq!(*rx.first_to_disconnect.lock(), Timestamp::default());
}

#[tokio::test]
async fn bootstrap_replay_skips_empty_messages_and_respects_a_canceled_reader() {
    use crate::{BOOTSTRAP_TRACE_LIMIT, BootstrapTracer};
    use s3lite_admin_types::{TRACE_BOOTSTRAP, TraceInfo};
    use s3lite_ctx::Ctx;
    use s3lite_kernel::domain::kernel::pubsub;
    use tokio::sync::mpsc;
    use tokio_util::sync::CancellationToken;

    let bounded = BootstrapTracer::default();
    for _ in 0..BOOTSTRAP_TRACE_LIMIT {
        bounded.record(TraceInfo::default());
    }
    bounded.record(TraceInfo { message: "last admitted".into(), ..Default::default() });
    bounded.record(TraceInfo { message: "overflow".into(), ..Default::default() });
    let stored = bounded.events();
    assert_eq!(stored.len(), BOOTSTRAP_TRACE_LIMIT + 1);
    assert_eq!(stored.last().unwrap().message, "last admitted");

    let tracer = BootstrapTracer::default();
    let event = TraceInfo {
        trace_type: TRACE_BOOTSTRAP,
        message: "configuration ready".into(),
        ..Default::default()
    };
    tracer.record(TraceInfo { message: String::new(), ..event.clone() });
    tracer.record(event.clone());
    let trace = pubsub::new(1);
    let (sender, mut receiver) = mpsc::channel(2);
    let subscriber = CancellationToken::new();
    trace.subscribe(TRACE_BOOTSTRAP, sender, subscriber.clone(), None).unwrap();
    let canceled = Ctx::background();
    canceled.cancel();
    tracer.publish(&canceled, &trace);
    assert!(matches!(receiver.try_recv(), Err(mpsc::error::TryRecvError::Empty)));
    tracer.publish(&Ctx::background(), &trace);
    assert_eq!(receiver.try_recv().unwrap(), event);
    assert!(matches!(receiver.try_recv(), Err(mpsc::error::TryRecvError::Empty)));
    subscriber.cancel();
    assert!(receiver.recv().await.is_none());
}
