use super::*;

#[test]
fn incomplete_expiry_counts_keep_the_configured_reason_set() {
    use crate::{ILM_INCOMPLETE_ERROR, ILM_INCOMPLETE_LOCKED, new_ilm_incomplete_stats};

    let stats = new_ilm_incomplete_stats(&[ILM_INCOMPLETE_LOCKED, ILM_INCOMPLETE_ERROR]);
    let before = stats.snapshot();
    stats.add(ILM_INCOMPLETE_LOCKED);
    stats.add(ILM_INCOMPLETE_LOCKED);
    stats.add("arbitrary-label");
    assert_eq!(before[ILM_INCOMPLETE_LOCKED], 0);
    assert_eq!(
        stats.snapshot(),
        HashMap::from([(ILM_INCOMPLETE_LOCKED.to_string(), 2), (ILM_INCOMPLETE_ERROR.to_string(), 0)])
    );
}

#[test]
fn sample_families_keep_names_labels_help_and_sample_kind() {
    use crate::SampleFamily;
    use s3lite_promkit::Kind;

    let requests =
        SampleFamily::new("s3lite", "s3", "requests_total", "Completed S3 requests").labelled(&["api", "bucket"]);
    let counter = requests.counter(9.0, &["GetObject", "photos"]);
    assert_eq!(
        (counter.name.as_str(), counter.help.as_str()),
        ("s3lite_s3_requests_total", "Completed S3 requests")
    );
    assert_eq!((counter.kind, counter.value), (Kind::Counter, 9.0));
    assert_eq!(
        counter.labels,
        [
            ("api".to_owned(), "GetObject".to_owned()),
            ("bucket".to_owned(), "photos".to_owned())
        ]
    );

    let inflight = SampleFamily::new("s3lite", "", "inflight", "Current S3 requests");
    let gauge = inflight.gauge(2.0, &[]);
    assert_eq!(
        (gauge.name.as_str(), gauge.kind, gauge.value),
        ("s3lite_inflight", Kind::Gauge, 2.0)
    );
    assert!(gauge.labels.is_empty());
}

#[test]
fn request_latency_histogram_preserves_cumulative_buckets_and_label_scope() {
    use crate::{MetricDescription, get_histogram_metrics, ttfb_histogram};
    use s3lite_promkit::Collector;

    let hist = ttfb_histogram("Time until the first byte", &["api", "bucket"]);
    let operation = hist.with_label_values(&["GetObject", "Photos"]);
    operation.observe(0.075);
    operation.observe(12.0);
    let family = hist.collect();
    assert_eq!(family.len(), 1);
    assert_eq!(family[0].name(), "s3_ttfb_seconds");
    assert_eq!(family[0].help(), "Time until the first byte");

    let description = MetricDescription {
        name: "ttfb".into(),
        ..Default::default()
    };
    let metrics = get_histogram_metrics(&hist, description, true, true);
    let counts = metrics
        .iter()
        .map(|metric| (metric.variable_labels["le"].as_str(), metric.value))
        .collect::<Vec<_>>();
    assert_eq!(
        counts,
        [
            ("0.050", 0.0),
            ("0.100", 1.0),
            ("0.250", 1.0),
            ("0.500", 1.0),
            ("1.000", 1.0),
            ("2.500", 1.0),
            ("5.000", 1.0),
            ("10.000", 1.0),
            ("+Inf", 2.0),
        ]
    );
    assert!(metrics.iter().all(|metric| {
        metric.description.name == "ttfb"
            && metric.variable_labels["api"] == "getobject"
            && metric.variable_labels["bucket"] == "Photos"
    }));
}

#[test]
fn limited_histograms_keep_nonbucket_samples_and_the_first_buckets_by_name() {
    use crate::{MetricDescription, V2_METRICS_MAX_BUCKETS, get_histogram_metrics};
    use s3lite_promkit::{HistogramOpts, HistogramVec};

    let hist = HistogramVec::new(
        HistogramOpts::new("latency", "Latency").buckets(vec![1.0]),
        &["api", "bucket"],
    )
    .unwrap();
    hist.with_label_values(&["ListBuckets", ""]).observe(0.5);
    for index in (0..=V2_METRICS_MAX_BUCKETS).rev() {
        let bucket = format!("bucket-{index:03}");
        hist.with_label_values(&["GetObject", &bucket]).observe(0.75);
    }

    let description = MetricDescription::default();
    let limited = get_histogram_metrics(&hist, description.clone(), false, true);
    assert_eq!(limited.len(), (V2_METRICS_MAX_BUCKETS + 1) * 2);
    assert_eq!(limited[0].variable_labels["api"], "ListBuckets");
    assert_eq!(limited[0].variable_labels["bucket"], "");
    assert_eq!(limited[2].variable_labels["bucket"], "bucket-000");
    let first_excluded = format!("bucket-{V2_METRICS_MAX_BUCKETS:03}");
    assert!(
        !limited
            .iter()
            .any(|metric| metric.variable_labels["bucket"] == first_excluded)
    );

    let unlimited = get_histogram_metrics(&hist, description, false, false);
    let restored = unlimited
        .iter()
        .filter(|metric| metric.variable_labels["bucket"] == first_excluded)
        .collect::<Vec<_>>();
    assert_eq!(restored.len(), 2);
    assert!(
        restored
            .iter()
            .all(|metric| metric.variable_labels["api"] == "GetObject" && metric.value == 1.0)
    );
}

#[tokio::test]
async fn tier_metrics_report_per_tier_counts_and_histogram_observations() {
    use crate::TierMetrics;
    use std::time::Duration;

    let histogram = s3lite_promkit::HistogramVec::new(
        s3lite_promkit::HistogramOpts::new("tier_latency", "Tier latency").buckets(vec![1.0, 2.0]),
        &["tier"],
    )
    .unwrap();
    let metrics = TierMetrics { rw_mutex: Default::default(), requests_count: Default::default(), histogram };
    metrics.observe("COLD", Duration::from_millis(500));
    metrics.observe("WARM", Duration::from_secs(3));
    metrics.log_success("COLD");
    metrics.log_failure("WARM");
    let report = metrics.report().await;
    let cold = report
        .iter()
        .find(|metric| {
            metric.description.name == crate::TIER_REQUESTS_SUCCESS && metric.variable_labels["tier"] == "COLD"
        })
        .unwrap();
    let warm = report
        .iter()
        .find(|metric| {
            metric.description.name == crate::TIER_REQUESTS_FAILURE && metric.variable_labels["tier"] == "WARM"
        })
        .unwrap();
    let positive_infinity = report
        .iter()
        .filter(|metric| {
            metric.description.name == crate::TTLB_DISTRIBUTION && metric.variable_labels["le"] == "+Inf"
        })
        .count();
    assert_eq!((cold.value, warm.value, positive_infinity), (1.0, 1.0, 2));
}

#[test]
fn v2_samples_preserve_descriptions_and_clone_their_label_and_histogram_maps() {
    use crate::{COUNTER_METRIC, MetricDescription, MetricV2};

    let description = MetricDescription::new(
        "s3lite_node".into(),
        "requests".into(),
        "retries".into(),
        "Retries per operation",
        COUNTER_METRIC,
    );
    assert_eq!(description.namespace, "s3lite_node");
    assert_eq!(description.subsystem, "requests");
    assert_eq!(description.name, "retries");
    assert_eq!(description.help, "Retries per operation");
    let scalar = MetricV2::of(description.clone(), 12.5).labelled([("operation", "GET".into())]);
    assert_eq!(scalar.description, description);
    assert_eq!(scalar.value, 12.5);
    assert!(scalar.histogram.is_empty());
    assert_eq!(scalar.variable_labels["operation"], "GET");

    let mut histogram = MetricV2::histogram(description, "le", HashMap::from([("0.1".into(), 3), ("1".into(), 7)]))
        .labelled([("operation", "PUT".into()), ("bucket", "photos".into())]);
    histogram.static_labels.insert("cluster".into(), "local".into());
    histogram.value = 7.0;

    let mut snapshot = histogram.clone_();
    assert_eq!(snapshot.description, histogram.description);
    assert_eq!(snapshot.value, histogram.value);
    assert_eq!(snapshot.histogram_bucket_label, "le");
    assert_eq!(snapshot.static_labels, histogram.static_labels);
    assert_eq!(snapshot.variable_labels, histogram.variable_labels);
    assert_eq!(snapshot.histogram, histogram.histogram);

    snapshot.description.help.clear();
    snapshot.histogram_bucket_label.clear();
    snapshot.static_labels.clear();
    snapshot.variable_labels.remove("bucket");
    snapshot.histogram.insert("1".into(), 9);
    assert_eq!(histogram.description.help, "Retries per operation");
    assert_eq!(histogram.histogram_bucket_label, "le");
    assert_eq!(histogram.static_labels["cluster"], "local");
    assert_eq!(histogram.variable_labels["bucket"], "photos");
    assert_eq!(histogram.histogram["1"], 7);
}

#[test]
fn registering_a_v2_reader_is_lazy_and_replaces_the_old_cache() {
    use crate::{MetricsDependencies, MetricsGroupOpts, MetricsGroupV2};
    use std::sync::Arc;
    use std::time::Duration;

    struct Dependencies;
    impl MetricsDependencies for Dependencies {
        fn dependencies_are_up(&self, _: &MetricsGroupOpts) -> bool {
            panic!("registration must not check process dependencies");
        }
    }

    static DEPS: Dependencies = Dependencies;
    let mut group = MetricsGroupV2 {
        cache_interval: Duration::from_secs(5),
        ..Default::default()
    };
    group.register_read(&DEPS, |_| async { panic!("registration must not read samples") });
    let first = group.metrics_cache.clone().unwrap();
    group.register_read(&DEPS, |_| async { panic!("replacement must not read samples") });

    assert!(!Arc::ptr_eq(&first, group.metrics_cache.as_ref().unwrap()));
    assert_eq!(group.cache_interval, Duration::from_secs(5));
}
