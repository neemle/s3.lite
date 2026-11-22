//! The conversion of a Prometheus histogram into v2 metrics: one metric per upper bound, the labels it carries and the
//! limit on the number of buckets a scrape reports.

use s3lite_service_core::cmd::AppState;
use crate::HISTOGRAM_METRIC;
use s3lite_service_core::cmd::MetricDescription;
use s3lite_service_core::cmd::MetricV2;
use s3lite_service_core::cmd::NODE_METRIC_NAMESPACE;
use crate::S3_METRIC_NAMESPACE;
use s3lite_service_core::cmd::V2_METRICS_MAX_BUCKETS;
use anyhow::anyhow;
use s3lite_service_core::cmd::get_histogram_metrics;
fn histogram(label_names: &[&str]) -> prom::HistogramVec {
    prom::HistogramVec::new(prom::HistogramOpts::new("latency_seconds", "Latency").buckets(vec![1.0, 2.0]), label_names).unwrap()
}

fn description() -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE, S3_METRIC_NAMESPACE, Cow::Borrowed("ttfb"), "Time to first byte", HISTOGRAM_METRIC)
}

fn counts_by_bound(metrics: &[MetricV2], api: &str) -> Vec<(String, f64)> {
    let mut counts: Vec<(String, f64)> = metrics.iter().filter(|metric| metric.variable_labels["api"] == api).map(|metric| (metric.variable_labels["le"].clone(), metric.value)).collect();
    counts.sort_by(|left, right| left.0.cmp(&right.0));
    counts
}

#[test]
fn a_histogram_gives_a_cumulative_count_per_upper_bound_and_for_infinity() {
    let hist = histogram(&["api"]);
    hist.with_label_values(&["GetObject"]).observe(0.5);
    hist.with_label_values(&["GetObject"]).observe(1.5);
    hist.with_label_values(&["GetObject"]).observe(9.0);
    let metrics = get_histogram_metrics(&hist, description(), false, false);
    assert_eq!(counts_by_bound(&metrics, "GetObject"), [("+Inf".to_string(), 3.0), ("1.000".to_string(), 1.0), ("2.000".to_string(), 2.0)]);
    assert!(metrics.iter().all(|metric| metric.description == description()));
}

#[test]
fn the_api_label_is_lowercased_on_request_only() {
    let hist = histogram(&["api"]);
    hist.with_label_values(&["GetObject"]).observe(0.5);
    let lowered = get_histogram_metrics(&hist, description(), true, false);
    assert!(lowered.iter().all(|metric| metric.variable_labels["api"] == "getobject"));
    let kept = get_histogram_metrics(&hist, description(), false, false);
    assert!(kept.iter().all(|metric| metric.variable_labels["api"] == "GetObject"));
}

fn bucket_histogram(bucket_count: usize) -> prom::HistogramVec {
    let hist = histogram(&["api", "bucket"]);
    for number in 0..bucket_count {
        hist.with_label_values(&["PutObject", &format!("bucket-{number:03}")]).observe(0.5);
    }
    hist.with_label_values(&["PutObject", ""]).observe(0.5);
    hist
}

fn buckets_of(metrics: &[MetricV2]) -> std::collections::BTreeSet<String> {
    metrics.iter().map(|metric| metric.variable_labels["bucket"].clone()).collect()
}

#[test]
fn the_buckets_are_limited_to_the_first_hundred_by_name_and_what_has_no_bucket_is_kept() {
    let metrics = get_histogram_metrics(&bucket_histogram(V2_METRICS_MAX_BUCKETS + 5), description(), false, true);
    let buckets = buckets_of(&metrics);
    assert_eq!(buckets.len(), V2_METRICS_MAX_BUCKETS + 1, "a hundred buckets and the metrics of no bucket");
    assert!(buckets.contains("bucket-099") && !buckets.contains("bucket-100"));
    assert!(buckets.contains(""));
    assert_eq!(metrics.len(), 3 * (V2_METRICS_MAX_BUCKETS + 1));
}

#[test]
fn without_the_limit_every_bucket_is_reported() {
    let metrics = get_histogram_metrics(&bucket_histogram(V2_METRICS_MAX_BUCKETS + 5), description(), false, false);
    assert_eq!(buckets_of(&metrics).len(), V2_METRICS_MAX_BUCKETS + 6);
}

#[test]
fn fewer_buckets_than_the_limit_are_all_reported() {
    let metrics = get_histogram_metrics(&bucket_histogram(3), description(), false, true);
    assert_eq!(buckets_of(&metrics).len(), 4);
}

#[test]
fn a_process_whose_proc_cannot_be_read_reports_nothing() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    assert!(process_metrics_or_log(app, &Ctx::background(), Err(anyhow!("/proc is gone"))).is_empty());
}

#[test]
fn a_process_reports_its_uptime_and_what_its_stat_knows() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let stat = proc_self::ProcStat { cpu_seconds: 2.5, resident_bytes: 10, virtual_bytes: 20, start_time: 1_700_000_000.0 };
    let metrics = process_metrics_or_log(app, &Ctx::background(), Ok(stat));
    let value = |name: &str| metrics.iter().find(|metric| metric.description.name == name).map(|metric| metric.value);
    assert_eq!((value("cpu_total_seconds"), value("resident_memory_bytes"), value("virtual_memory_bytes"), value("starttime_seconds")), (Some(2.5), Some(10.0), Some(20.0), Some(1_700_000_000.0)));
    assert!(value("uptime_seconds").unwrap() >= 0.0);
    let bare = process_metrics_or_log(app, &Ctx::background(), Ok(proc_self::ProcStat::default()));
    assert!(bare.iter().all(|metric| metric.description.name != "cpu_total_seconds"));
}
