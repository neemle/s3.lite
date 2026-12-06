//! The v2 usage and replication metrics of a bucket, built from a data usage scan and the replication statistics.

use crate::metrics_v2::cluster_metrics::{
    bucket_replica_metrics, bucket_replication_metrics, bucket_target_metrics,
    bucket_usage_metrics,
};
use s3lite_types::cmd::{BucketReplicationStat, BucketStats, BucketUsageInfo};
use std::collections::HashMap;
use crate::cmd::{MetricV2, QUOTA_SUBSYSTEM};
use s3lite_admin_types as admin_types;

fn usage() -> BucketUsageInfo {
    BucketUsageInfo {
        size: 1_000,
        objects_count: 4,
        versions_count: 6,
        delete_markers_count: 2,
        object_sizes_histogram: HashMap::from([("LESS_THAN_1024_B".to_string(), 4)]),
        object_versions_histogram: HashMap::from([("SINGLE_VERSION".to_string(), 2)]),
        ..Default::default()
    }
}

fn names(metrics: &[MetricV2]) -> Vec<String> {
    metrics.iter().map(|metric| metric.description.name.to_string()).collect()
}

fn value_of(metrics: &[MetricV2], name: &str) -> f64 {
    metrics.iter().find(|metric| metric.description.name == name).unwrap_or_else(|| panic!("no {name} in {:?}", names(metrics))).value
}

fn stats_with_proxy() -> BucketStats {
    let mut stats = BucketStats::default();
    stats.replication_stats.replica_size = 700;
    stats.replication_stats.replica_count = 7;
    stats.proxy_stats = admin_types::ProxyMetric {
        get_total: 1,
        head_total: 2,
        put_tag_total: 3,
        get_tag_total: 4,
        rmv_tag_total: 5,
        get_failed_total: 6,
        head_failed_total: 7,
        put_tag_failed_total: 8,
        get_tag_failed_total: 9,
        rmv_tag_failed_total: 10,
    };
    stats
}

fn target_stat() -> BucketReplicationStat {
    let mut stat = BucketReplicationStat { replicated_size: 5_000, replicated_count: 5, ..Default::default() };
    stat.failed.last_minute = admin_types::RStat { count: 1.0, bytes: 10 };
    stat.failed.last_hour = admin_types::RStat { count: 2.0, bytes: 20 };
    stat.failed.totals = admin_types::RStat { count: 3.0, bytes: 30 };
    stat
}

#[test]
fn the_usage_of_a_bucket_is_its_size_objects_versions_and_markers() {
    let metrics = bucket_usage_metrics("alpha", &usage(), 0);
    assert_eq!(metrics.len(), 4);
    assert!(metrics.iter().all(|metric| metric.variable_labels["bucket"] == "alpha"));
    assert_eq!((value_of(&metrics, "total_bytes"), value_of(&metrics, "object_total"), value_of(&metrics, "version_total"), value_of(&metrics, "deletemarker_total")), (1_000.0, 4.0, 6.0, 2.0));
}

#[test]
fn a_bucket_with_a_quota_reports_it_as_well() {
    let metrics = bucket_usage_metrics("alpha", &usage(), 4_096);
    assert_eq!(metrics.len(), 5);
    assert_eq!(metrics[4].description.subsystem, QUOTA_SUBSYSTEM);
    assert_eq!(metrics[4].value, 4_096.0);
}

#[test]
fn the_replica_and_proxy_counters_of_a_bucket_carry_the_bucket_label_except_the_failed_proxy_counters() {
    let metrics = bucket_replica_metrics("alpha", &stats_with_proxy());
    assert_eq!(metrics.len(), 12);
    let labelled: Vec<&MetricV2> = metrics.iter().filter(|metric| metric.variable_labels.get("bucket").map(String::as_str) == Some("alpha")).collect();
    assert_eq!(labelled.len(), 7);
    assert_eq!(labelled.iter().map(|metric| metric.value).collect::<Vec<_>>(), [700.0, 7.0, 1.0, 2.0, 3.0, 4.0, 5.0]);
    let unlabelled: Vec<f64> = metrics.iter().filter(|metric| metric.variable_labels.is_empty()).map(|metric| metric.value).collect();
    assert_eq!(unlabelled, [6.0, 7.0, 8.0, 9.0, 10.0]);
}

#[test]
fn the_replication_of_a_bucket_to_a_target_has_its_failures_its_volume_and_its_latency() {
    let metrics = bucket_target_metrics("alpha", "arn:s3lite:replication::1:dest", &target_stat());
    assert_eq!(metrics.len(), 9, "eight counters and the latency of the uploads");
    assert!(metrics.iter().all(|metric| metric.variable_labels["bucket"] == "alpha" && metric.variable_labels["targetArn"] == "arn:s3lite:replication::1:dest"));
    let latency = metrics.last().unwrap();
    assert_eq!(latency.variable_labels["operation"], "upload");
    assert_eq!(latency.histogram_bucket_label, "range");
    let sent: Vec<f64> = metrics.iter().filter(|metric| metric.description.name.contains("sent")).map(|metric| metric.value).collect();
    assert_eq!(sent, [5_000.0, 5.0]);
}

#[test]
fn a_target_that_denied_access_reports_the_credential_errors() {
    let mut stat = target_stat();
    stat.failed.err_counts.insert("AccessDenied".to_string(), 4);
    stat.failed.err_counts.insert("Timeout".to_string(), 9);
    let metrics = bucket_target_metrics("alpha", "arn", &stat);
    assert_eq!(metrics.len(), 10);
    assert_eq!(metrics.last().unwrap().value, 4.0);
}

#[test]
fn a_bucket_without_statistics_has_no_replication_metrics() {
    assert!(bucket_replication_metrics("alpha", None).is_empty());
}

#[test]
fn a_bucket_with_statistics_but_no_replication_to_a_target_reports_the_replica_counters_only() {
    let mut stats = stats_with_proxy();
    stats.replication_stats.stats.insert("arn-idle".to_string(), BucketReplicationStat::default());
    assert_eq!(bucket_replication_metrics("alpha", Some(&stats)).len(), 12);
}

#[test]
fn a_bucket_replicating_to_a_target_reports_the_replica_counters_and_the_target() {
    let mut stats = stats_with_proxy();
    stats.replication_stats.stats.insert("arn-1".to_string(), target_stat());
    let metrics = bucket_replication_metrics("alpha", Some(&stats));
    assert_eq!(metrics.len(), 12 + 9);
}
