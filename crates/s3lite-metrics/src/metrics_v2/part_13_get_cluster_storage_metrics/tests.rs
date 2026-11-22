//! The conversion of v2 metrics into Prometheus samples: counters, gauges and histograms, the samples that break the
//! naming rules, and the samples of a channel of metrics.

use s3lite_service_core::cmd::COUNTER_METRIC;
use s3lite_service_core::cmd::DRIVE_SUBSYSTEM;
use s3lite_service_core::cmd::GAUGE_METRIC;
use crate::HISTOGRAM_METRIC;
use std::collections::HashMap;
use s3lite_service_core::cmd::MetricDescription;
use s3lite_service_core::cmd::MetricTypeV2;
use s3lite_service_core::cmd::MetricV2;
use s3lite_service_core::cmd::NODE_METRIC_NAMESPACE;
use crate::collect_metric;
use crate::drain_samples;
fn description(kind: MetricTypeV2) -> MetricDescription {
    MetricDescription::new(NODE_METRIC_NAMESPACE, DRIVE_SUBSYSTEM, Cow::Borrowed("errors_total"), "Drive errors", kind)
}

fn labels(pairs: &[(&str, &str)]) -> (Vec<String>, Vec<String>) {
    (pairs.iter().map(|(name, _)| name.to_string()).collect(), pairs.iter().map(|(_, value)| value.to_string()).collect())
}

fn label_pairs(sample: &prom::Sample) -> Vec<(&str, &str)> {
    let mut pairs: Vec<(&str, &str)> = sample.labels.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
    pairs.sort();
    pairs
}

#[test]
fn a_counter_and_a_gauge_become_one_sample_of_their_kind() {
    let (names, values) = labels(&[("drive", "/d1")]);
    let mut out = Vec::new();
    collect_metric(MetricV2::of(description(COUNTER_METRIC), 3.0), names.clone(), values.clone(), &mut out);
    collect_metric(MetricV2::of(description(GAUGE_METRIC), 4.0), names, values, &mut out);
    assert_eq!(out.len(), 2);
    assert_eq!((out[0].name.as_str(), out[0].help.as_str(), out[0].kind, out[0].value), ("minio_node_drive_errors_total", "Drive errors", prom::Kind::Counter, 3.0));
    assert_eq!((out[1].kind, out[1].value), (prom::Kind::Gauge, 4.0));
    assert_eq!(label_pairs(&out[0]), [("drive", "/d1")]);
}

#[test]
fn the_static_labels_are_constant_labels_of_the_sample() {
    let mut metric = MetricV2::of(description(GAUGE_METRIC), 1.0);
    metric.static_labels.insert("tier".to_string(), "hot".to_string());
    let mut out = Vec::new();
    collect_metric(metric, Vec::new(), Vec::new(), &mut out);
    assert_eq!(label_pairs(&out[0]), [("tier", "hot")]);
}

#[test]
fn a_histogram_becomes_one_gauge_per_bucket_named_by_the_bucket_label() {
    let metric = MetricV2::histogram(description(HISTOGRAM_METRIC), "range", HashMap::from([("0-1k".to_string(), 3), ("1k-1m".to_string(), 5)]));
    let (names, values) = labels(&[("bucket", "alpha")]);
    let mut out = Vec::new();
    collect_metric(metric, names, values, &mut out);
    out.sort_by(|left, right| left.value.total_cmp(&right.value));
    assert_eq!(out.len(), 2);
    assert_eq!((out[0].kind, out[0].value), (prom::Kind::Gauge, 3.0));
    assert_eq!(label_pairs(&out[0]), [("bucket", "alpha"), ("range", "0-1k")]);
    assert_eq!(label_pairs(&out[1]), [("bucket", "alpha"), ("range", "1k-1m")]);
}

#[test]
fn a_sample_that_breaks_the_naming_rules_is_left_out() {
    let mut out = Vec::new();
    let (names, values) = labels(&[("bad-label", "x")]);
    collect_metric(MetricV2::of(description(GAUGE_METRIC), 1.0), names, values, &mut out);
    let (names, values) = labels(&[("drive", "/d1"), ("drive", "/d2")]);
    collect_metric(MetricV2::of(description(GAUGE_METRIC), 1.0), names, values, &mut out);
    let no_help = MetricDescription::new(NODE_METRIC_NAMESPACE, DRIVE_SUBSYSTEM, Cow::Borrowed("errors_total"), "", GAUGE_METRIC);
    collect_metric(MetricV2::of(no_help, 1.0), Vec::new(), Vec::new(), &mut out);
    assert!(out.is_empty());
}

#[test]
fn the_samples_that_break_the_naming_rules_are_left_out_with_the_debug_log_on_as_well() {
    let mut out = Vec::new();
    let (names, values) = labels(&[("bad-label", "x")]);
    collect_metric_logging(true, MetricV2::of(description(GAUGE_METRIC), 1.0), names, values, &mut out);
    assert!(out.is_empty());
    collect_metric_logging(true, MetricV2::of(description(GAUGE_METRIC), 1.0), Vec::new(), Vec::new(), &mut out);
    assert_eq!(out.len(), 1, "a valid sample is kept");
}

#[tokio::test]
async fn the_samples_of_a_channel_are_collected_until_it_closes() {
    let (sender, receiver) = mpsc::channel(4);
    sender.send(MetricV2::of(description(GAUGE_METRIC), 1.0).labelled([("drive", "/d1".to_string())])).await.unwrap();
    sender.send(MetricV2::of(description(COUNTER_METRIC), 2.0)).await.unwrap();
    drop(sender);
    let samples = drain_samples(Some(receiver)).await;
    assert_eq!(samples.iter().map(|sample| sample.value).collect::<Vec<_>>(), [1.0, 2.0]);
    assert_eq!(label_pairs(&samples[0]), [("drive", "/d1")]);
}

#[tokio::test]
async fn no_channel_has_no_samples() {
    assert!(drain_samples(None).await.is_empty());
}
