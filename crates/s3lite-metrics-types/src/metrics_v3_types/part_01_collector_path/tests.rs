//! The pure parts of the v3 metric types: collector paths, metric values with their label rules, the histogram conversion.

use s3lite_service_core::cmd::AppState;
use std::sync::Arc;
use s3lite_service_core::cmd::BucketMetricsLoaderFn;
use s3lite_service_core::cmd::CollectorPath;
use std::collections::HashMap;
use s3lite_service_core::cmd::HistogramSelection;
use s3lite_service_core::cmd::MetricType;
use s3lite_service_core::cmd::MetricValue;
use s3lite_service_core::cmd::MetricValues;
use s3lite_service_core::cmd::MetricsCache;
use s3lite_service_core::cmd::MetricsLoaderFn;
use anyhow::anyhow;
use crate::join_bucket_loaders;
use crate::join_loaders;
use crate::metric_type_string;
use s3lite_service_core::cmd::metric_type_to_prom;
use crate::new_counter_md;
use crate::new_gauge_md;
use s3lite_service_core::cmd::new_metric_values;
use crate::new_metrics_cache;
use crate::set_histogram_values;
fn gauge_values(labels: &[&str]) -> MetricValues {
    let descriptor = new_gauge_md("level", "The level", labels);
    new_metric_values(HashMap::from([(descriptor.name.clone(), descriptor)]))
}

fn samples_of(metrics: &MetricValues, name: &str) -> Vec<(HashMap<String, String>, f64)> {
    metrics.values.get(name).map(|samples| samples.iter().map(|sample| (sample.labels.clone(), sample.value)).collect()).unwrap_or_default()
}

#[test]
fn a_collector_path_becomes_a_snake_case_metric_prefix() {
    assert_eq!(CollectorPath("/cluster/erasure-set").metric_prefix(), "minio_cluster_erasure_set");
    assert_eq!(CollectorPath("/api/requests").metric_prefix(), "minio_api_requests");
    assert_eq!(CollectorPath("scanner").metric_prefix(), "minio_scanner");
}

#[test]
fn a_collector_path_is_a_descendant_of_itself_and_of_its_ancestors_only() {
    let cases = [
        ("/a/b", "/a", true),
        ("/a", "/a", true),
        ("/a/b/c", "/a/", true),
        ("/a/b/c", "/a/b", true),
        ("/abc", "/ab", false),
        ("/abd/a", "/ab", false),
        ("/a", "/a/b", false),
        ("/a", "/b", false),
    ];
    for (path, ancestor, expected) in cases {
        assert_eq!(CollectorPath(path).is_descendant_of(ancestor), expected, "{path} below {ancestor}");
    }
}

#[test]
fn the_metric_types_have_their_names_and_prometheus_kinds() {
    assert_eq!(metric_type_string(MetricType::Counter), "counter");
    assert_eq!(metric_type_string(MetricType::Gauge), "gauge");
    assert_eq!(metric_type_to_prom(MetricType::Counter), prom::Kind::Counter);
    assert_eq!(metric_type_to_prom(MetricType::Gauge), prom::Kind::Gauge);
}

#[test]
fn a_descriptor_remembers_the_set_of_its_labels() {
    let mut descriptor = new_counter_md("requests_total", "Requests", &["api", "bucket"]);
    assert_eq!(descriptor.type_, MetricType::Counter);
    assert!(descriptor.label_set.is_none());
    let mut first: Vec<String> = descriptor.get_label_set().iter().cloned().collect();
    first.sort();
    assert_eq!(first, ["api", "bucket"]);
    assert!(descriptor.label_set.is_some(), "the set is kept for the next call");
    assert_eq!(descriptor.get_label_set().len(), 2);
    assert_eq!(descriptor.to_prom_name("minio_api"), "minio_api_requests_total");
    assert_eq!(new_gauge_md("g", "help", &[]).type_, MetricType::Gauge);
}

#[test]
fn a_value_is_stored_with_its_labels_and_zero_is_not() {
    let mut metrics = gauge_values(&["bucket", "pool"]);
    metrics.set("level", 5.0, &["pool", "0", "bucket", "alpha"]);
    metrics.set("level", 0.0, &["pool", "1", "bucket", "alpha"]);
    metrics.set("level", -1.0, &["pool", "2", "bucket", "alpha"]);
    let stored = samples_of(&metrics, "level");
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].1, 5.0);
    assert_eq!(stored[0].0["bucket"], "alpha");
    assert_eq!(stored[0].0["pool"], "0");
}

#[test]
#[should_panic(expected = "metric has no description: unknown")]
fn a_value_of_a_metric_without_description_is_a_bug() {
    gauge_values(&[]).set("unknown", 1.0, &[]);
}

#[test]
#[should_panic(expected = "labels must be a list of ordered key-value pairs")]
fn labels_must_come_in_pairs() {
    gauge_values(&["bucket"]).set("level", 1.0, &["bucket"]);
}

#[test]
#[should_panic(expected = "invalid label: pool (metric: level)")]
fn a_label_the_descriptor_does_not_have_is_a_bug() {
    gauge_values(&["bucket"]).set("level", 1.0, &["pool", "0"]);
}

#[test]
#[should_panic(expected = "not all labels were given values")]
fn every_label_of_the_descriptor_needs_a_value() {
    gauge_values(&["bucket", "pool"]).set("level", 1.0, &["bucket", "alpha"]);
}

#[test]
fn the_values_become_samples_with_the_labels_in_descriptor_order_and_the_constant_labels() {
    let mut metrics = gauge_values(&["bucket", "pool"]);
    metrics.set("level", 7.0, &["pool", "3", "bucket", "beta"]);
    let samples = metrics.to_prom_metrics("minio_test", &HashMap::from([("server".to_string(), "node-1".to_string())]));
    assert_eq!(samples.len(), 1);
    let sample = &samples[0];
    assert_eq!((sample.name.as_str(), sample.help.as_str(), sample.kind, sample.value), ("minio_test_level", "The level", prom::Kind::Gauge, 7.0));
    assert_eq!(sample.labels, [("bucket".to_string(), "beta".to_string()), ("pool".to_string(), "3".to_string()), ("server".to_string(), "node-1".to_string())]);
}

#[test]
fn a_label_a_sample_lacks_is_exported_empty() {
    let mut metrics = gauge_values(&["bucket"]);
    metrics.values.insert("level".into(), vec![MetricValue { labels: HashMap::new(), value: 2.0 }]);
    let samples = metrics.to_prom_metrics("minio_test", &HashMap::new());
    assert_eq!(samples[0].labels, [("bucket".to_string(), String::new())]);
}

fn latency_histogram() -> prom::HistogramVec {
    let histogram = prom::HistogramVec::new(prom::HistogramOpts::new("latency_seconds", "Latency").buckets(vec![1.0, 2.0]), &["api", "bucket"]).unwrap();
    histogram.with_label_values(&["get", "alpha"]).observe(0.5);
    histogram.with_label_values(&["get", "alpha"]).observe(1.5);
    histogram.with_label_values(&["put", "beta"]).observe(3.0);
    histogram
}

fn histogram_values() -> MetricValues {
    let descriptor = new_counter_md("latency", "Latency", &["name", "bucket", "le", "type"]);
    new_metric_values(HashMap::from([(descriptor.name.clone(), descriptor)]))
}

fn le_counts(metrics: &MetricValues, bucket: &str) -> Vec<(String, f64)> {
    let mut counts: Vec<(String, f64)> = samples_of(metrics, "latency").into_iter().filter(|(labels, _)| labels["bucket"] == bucket).map(|(labels, value)| (labels["le"].clone(), value)).collect();
    counts.sort_by(|left, right| left.0.cmp(&right.0));
    counts
}

#[test]
fn a_histogram_becomes_one_cumulative_count_per_upper_bound_with_renamed_labels() {
    let mut metrics = histogram_values();
    let rename = HashMap::from([("api".to_string(), "name".to_string())]);
    metrics.set_histogram("latency", &latency_histogram(), &HistogramSelection { rename_labels: &rename, bucket_filter: &[], extra_labels: &["type", "s3"] });
    assert_eq!(le_counts(&metrics, "alpha"), [("+Inf".to_string(), 2.0), ("1.000".to_string(), 1.0), ("2.000".to_string(), 2.0)]);
    assert_eq!(le_counts(&metrics, "beta"), [("+Inf".to_string(), 1.0)], "the bounds nothing reached carry no value");
    let sample = samples_of(&metrics, "latency").into_iter().find(|(labels, _)| labels["bucket"] == "beta").unwrap();
    assert_eq!((sample.0["name"].as_str(), sample.0["type"].as_str()), ("put", "s3"));
}

#[test]
fn a_histogram_is_limited_to_the_buckets_asked_for() {
    let mut metrics = histogram_values();
    let rename = HashMap::from([("api".to_string(), "name".to_string())]);
    metrics.set_histogram("latency", &latency_histogram(), &HistogramSelection { rename_labels: &rename, bucket_filter: &["beta".to_string()], extra_labels: &["type", "s3"] });
    assert!(le_counts(&metrics, "alpha").is_empty());
    assert_eq!(le_counts(&metrics, "beta").len(), 1);
}

#[test]
#[should_panic(expected = "metric has no description: missing")]
fn a_histogram_of_a_metric_without_description_is_a_bug() {
    let rename = HashMap::new();
    histogram_values().set_histogram("missing", &latency_histogram(), &HistogramSelection { rename_labels: &rename, bucket_filter: &[], extra_labels: &[] });
}

#[test]
fn histogram_values_become_one_sample_per_range() {
    let descriptor = new_counter_md("sizes", "Sizes", &["range", "bucket"]);
    let mut metrics = new_metric_values(HashMap::from([(descriptor.name.clone(), descriptor)]));
    set_histogram_values(&mut metrics, "sizes", &HashMap::from([("0-1k".to_string(), 3_u32), ("1k-1m".to_string(), 0_u32)]), &["bucket", "alpha"]);
    let stored = samples_of(&metrics, "sizes");
    assert_eq!(stored.len(), 1, "an empty range is not exported");
    assert_eq!((stored[0].0["range"].as_str(), stored[0].0["bucket"].as_str(), stored[0].1), ("0-1k", "alpha", 3.0));
}

fn idle_cache() -> MetricsCache {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    Arc::try_unwrap(new_metrics_cache(app)).ok().expect("the cache is not shared")
}

fn recording_loader(order: &Arc<parking_lot::Mutex<Vec<u32>>>, step: u32, fail: bool) -> MetricsLoaderFn {
    let order = order.clone();
    Arc::new(move |_ctx: &Ctx, metrics: &mut MetricValues, _cache: &MetricsCache| {
        order.lock().push(step);
        metrics.values.insert(format!("step{step}").into(), Vec::new());
        if fail { Err(anyhow!("step {step} failed")) } else { Ok(()) }
    })
}

#[test]
fn joined_loaders_run_in_order() {
    let order = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let joined = join_loaders(vec![recording_loader(&order, 1, false), recording_loader(&order, 2, false)]);
    let mut metrics = MetricValues::default();
    joined(&Ctx::background(), &mut metrics, &idle_cache()).unwrap();
    assert_eq!(*order.lock(), [1, 2]);
    assert_eq!(metrics.values.len(), 2);
}

#[test]
fn the_first_error_of_the_joined_loaders_stops_them() {
    let order = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let joined = join_loaders(vec![recording_loader(&order, 1, false), recording_loader(&order, 2, true), recording_loader(&order, 3, false)]);
    let error = joined(&Ctx::background(), &mut MetricValues::default(), &idle_cache()).unwrap_err();
    assert_eq!(error.to_string(), "step 2 failed");
    assert_eq!(*order.lock(), [1, 2]);
}

#[test]
fn joined_bucket_loaders_hand_the_buckets_to_each_loader_and_stop_at_the_first_error() {
    let seen = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let loader = |tag: &'static str, fail: bool| -> BucketMetricsLoaderFn {
        let seen = seen.clone();
        Arc::new(move |_ctx: &Ctx, _metrics: &mut MetricValues, _cache: &MetricsCache, buckets: &[String]| {
            seen.lock().push(format!("{tag}:{}", buckets.join(",")));
            if fail { Err(anyhow!("{tag} failed")) } else { Ok(()) }
        })
    };
    let buckets = ["alpha".to_string(), "beta".to_string()];
    let cache = idle_cache();
    join_bucket_loaders(vec![loader("first", false), loader("second", false)])(&Ctx::background(), &mut MetricValues::default(), &cache, &buckets).unwrap();
    let error = join_bucket_loaders(vec![loader("third", true), loader("fourth", false)])(&Ctx::background(), &mut MetricValues::default(), &cache, &buckets).unwrap_err();
    assert_eq!(error.to_string(), "third failed");
    assert_eq!(*seen.lock(), ["first:alpha,beta", "second:alpha,beta", "third:alpha,beta"]);
}
