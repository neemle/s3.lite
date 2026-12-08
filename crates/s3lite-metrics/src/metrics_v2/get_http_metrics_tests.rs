//! The v2 HTTP and usage metrics built from the statistics of a node: what each series reports and which buckets a
//! scrape keeps.

use crate::cmd::{
    AppState, ClusterUsage, MetricV2, TeleState, V2_METRICS_MAX_BUCKETS, get_network_metrics,
};
use crate::metrics_v2::metrics_http::{bucket_http_metrics, server_http_metrics};
use crate::metrics_v2::cluster_metrics::cluster_usage_metrics;
use s3lite_types::cmd::{BucketUsageInfo, DataUsageInfo};
use std::time::Duration;
use std::collections::HashMap;
use crate::internal::http as xhttp;

fn tele() -> &'static TeleState {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    &app.tele
}

fn answered(status: u16) -> xhttp::ResponseStats {
    xhttp::ResponseStats::new(status, Duration::from_millis(40))
}

fn value_of(metrics: &[MetricV2], name: &str, labels: &[(&str, &str)]) -> Option<f64> {
    metrics
        .iter()
        .find(|metric| metric.description.name == name && labels.iter().all(|(label, value)| metric.variable_labels.get(*label).map(String::as_str) == Some(*value)))
        .map(|metric| metric.value)
}

#[test]
fn the_rejections_the_queue_and_the_incoming_requests_of_a_node_are_reported() {
    let tele = tele();
    tele.http_stats.rejected_requests_auth.store(2, std::sync::atomic::Ordering::SeqCst);
    tele.http_stats.rejected_requests_time.store(3, std::sync::atomic::Ordering::SeqCst);
    tele.http_stats.rejected_requests_header.store(4, std::sync::atomic::Ordering::SeqCst);
    tele.http_stats.rejected_requests_invalid.store(5, std::sync::atomic::Ordering::SeqCst);
    tele.http_stats.add_requests_in_queue(6);
    tele.http_stats.inc_s3_requests_incoming();
    tele.http_stats.inc_s3_requests_incoming();
    let metrics = server_http_metrics(tele);
    let value = |name: &str, labels: &[(&str, &str)]| value_of(&metrics, name, labels).unwrap_or_else(|| panic!("no {name}{labels:?}"));
    assert_eq!(value("auth_total", &[]), 2.0);
    assert_eq!(value("timestamp_total", &[]), 3.0);
    assert_eq!(value("header_total", &[]), 4.0);
    assert_eq!(value("invalid_total", &[]), 5.0);
    assert_eq!(value("waiting_total", &[]), 6.0);
    assert_eq!(value("incoming_total", &[]), 2.0);
}

#[test]
fn the_requests_of_a_node_are_reported_per_api_with_their_errors() {
    let tele = tele();
    tele.http_stats.current_s3_requests.inc("PutObject");
    tele.http_stats.update_stats("GetObject", &answered(200));
    tele.http_stats.update_stats("GetObject", &answered(404));
    tele.http_stats.update_stats("GetObject", &answered(503));
    tele.http_stats.update_stats("GetObject", &answered(499));
    let metrics = server_http_metrics(tele);
    let value = |name: &str, labels: &[(&str, &str)]| value_of(&metrics, name, labels).unwrap_or_else(|| panic!("no {name}{labels:?}"));
    assert_eq!(value("inflight_total", &[("api", "putobject")]), 1.0);
    assert_eq!(value("total", &[("api", "getobject")]), 4.0);
    assert_eq!(value("errors_total", &[("api", "getobject")]), 2.0);
    assert_eq!(value("4xx_errors_total", &[("api", "getobject")]), 1.0);
    assert_eq!(value("5xx_errors_total", &[("api", "getobject")]), 1.0);
    assert_eq!(value("canceled_total", &[("api", "getobject")]), 1.0);
}

#[test]
fn a_node_that_served_nothing_reports_only_its_counters_of_rejections_and_queue() {
    let metrics = server_http_metrics(tele());
    assert_eq!(metrics.len(), 6);
    assert!(metrics.iter().all(|metric| metric.value == 0.0 && metric.variable_labels.is_empty()));
}

#[test]
fn the_traffic_of_a_bucket_is_reported_in_each_direction_that_has_any() {
    let tele = tele();
    tele.bucket_conn_stats.inc_s3_input_bytes("alpha", 100);
    tele.bucket_conn_stats.inc_s3_output_bytes("beta", 250);
    let metrics = bucket_http_metrics(tele);
    assert_eq!(metrics.len(), 2);
    assert_eq!(value_of(&metrics, "received_bytes", &[("bucket", "alpha")]), Some(100.0));
    assert_eq!(value_of(&metrics, "sent_bytes", &[("bucket", "beta")]), Some(250.0));
    assert_eq!(value_of(&metrics, "sent_bytes", &[("bucket", "alpha")]), None, "nothing was sent for alpha");
}

#[test]
fn the_requests_of_a_bucket_are_reported_per_api() {
    let tele = tele();
    tele.bucket_conn_stats.inc_s3_input_bytes("alpha", 1);
    tele.bucket_http_stats.update_http_stats("alpha", "PutObject", None);
    tele.bucket_http_stats.update_http_stats("alpha", "GetObject", Some(&answered(200)));
    tele.bucket_http_stats.update_http_stats("alpha", "GetObject", Some(&answered(404)));
    tele.bucket_http_stats.update_http_stats("alpha", "GetObject", Some(&answered(500)));
    tele.bucket_http_stats.update_http_stats("alpha", "GetObject", Some(&answered(499)));
    let metrics = bucket_http_metrics(tele);
    let value = |name: &str, api: &str| value_of(&metrics, name, &[("bucket", "alpha"), ("api", api)]).unwrap_or_else(|| panic!("no {name} of {api}"));
    assert_eq!(value("inflight_total", "putobject"), 1.0);
    assert_eq!(value("total", "getobject"), 4.0);
    assert_eq!(value("4xx_errors_total", "getobject"), 1.0);
    assert_eq!(value("5xx_errors_total", "getobject"), 1.0);
    assert_eq!(value("canceled_total", "getobject"), 1.0);
}

#[test]
fn only_the_first_hundred_buckets_by_name_are_reported() {
    let tele = tele();
    for number in 0..(V2_METRICS_MAX_BUCKETS + 3) {
        tele.bucket_conn_stats.inc_s3_input_bytes(&format!("bucket-{number:03}"), 1);
    }
    let metrics = bucket_http_metrics(tele);
    assert_eq!(metrics.len(), V2_METRICS_MAX_BUCKETS);
    assert!(value_of(&metrics, "received_bytes", &[("bucket", "bucket-099")]).is_some());
    assert!(value_of(&metrics, "received_bytes", &[("bucket", "bucket-100")]).is_none());
}

#[test]
fn no_bucket_traffic_gives_no_bucket_metrics() {
    assert!(bucket_http_metrics(tele()).is_empty());
}

/// The usage of a bucket: (size, objects, versions, delete markers), then the histograms of the object sizes and version counts.
fn usage((size, objects, versions, markers): (u64, u64, u64, u64), sizes: &[(&str, u64)], version_counts: &[(&str, u64)]) -> BucketUsageInfo {
    let histogram = |entries: &[(&str, u64)]| entries.iter().map(|(range, count)| (range.to_string(), *count)).collect();
    BucketUsageInfo {
        size,
        objects_count: objects,
        versions_count: versions,
        delete_markers_count: markers,
        object_sizes_histogram: histogram(sizes),
        object_versions_histogram: histogram(version_counts),
        ..Default::default()
    }
}

fn two_buckets() -> DataUsageInfo {
    let mut info = DataUsageInfo::default();
    info.buckets_usage.insert("alpha".to_string(), usage((100, 3, 4, 1), &[("LESS_THAN_1024_B", 2), ("1_MB", 1)], &[("SINGLE_VERSION", 3)]));
    info.buckets_usage.insert("beta".to_string(), usage((50, 2, 2, 0), &[("LESS_THAN_1024_B", 5)], &[("SINGLE_VERSION", 1), ("2_10", 4)]));
    info
}

#[test]
fn the_usage_of_the_cluster_sums_the_buckets_and_merges_their_histograms() {
    let totals = ClusterUsage::of(&two_buckets());
    assert_eq!((totals.size, totals.objects_count, totals.versions_count, totals.delete_markers_count, totals.buckets_count), (150, 5, 6, 1, 2));
    assert_eq!(totals.object_sizes_histogram, HashMap::from([("LESS_THAN_1024_B".to_string(), 7), ("1_MB".to_string(), 1)]));
    assert_eq!(totals.object_versions_histogram, HashMap::from([("SINGLE_VERSION".to_string(), 4), ("2_10".to_string(), 4)]));
    assert_eq!(ClusterUsage::of(&DataUsageInfo::default()).buckets_count, 0);
}

#[test]
fn the_usage_of_the_cluster_is_reported_as_totals_and_two_distributions() {
    let metrics = cluster_usage_metrics(&two_buckets());
    assert_eq!(metrics.len(), 7);
    assert_eq!(value_of(&metrics, "total_bytes", &[]), Some(150.0));
    assert_eq!(value_of(&metrics, "object_total", &[]), Some(5.0));
    assert_eq!(value_of(&metrics, "version_total", &[]), Some(6.0));
    assert_eq!(value_of(&metrics, "deletemarker_total", &[]), Some(1.0));
    assert_eq!(value_of(&metrics, "total", &[]), Some(2.0), "the number of buckets");
    let distribution = metrics.iter().find(|metric| metric.description.name == "size_distribution").expect("the size distribution");
    assert_eq!(distribution.histogram_bucket_label, "range");
    assert_eq!(distribution.histogram["LESS_THAN_1024_B"], 7);
}

#[test]
fn the_network_traffic_is_reported_for_the_s3_api_and_for_the_internode_calls_of_a_distributed_node() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    app.tele.conn_stats.inc_s3_input_bytes(11);
    app.tele.conn_stats.inc_s3_output_bytes(22);
    app.tele.conn_stats.inc_internode_input_bytes(33);
    app.tele.conn_stats.inc_internode_output_bytes(44);
    let group = get_network_metrics(app);
    let metrics = s3lite_rt::block_on(group.get_value());
    assert_eq!(metrics.len(), 2, "a single node has no internode traffic");
    assert_eq!((value_of(&metrics, "sent_bytes", &[]), value_of(&metrics, "received_bytes", &[])), (Some(22.0), Some(11.0)));
    app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    let distributed = s3lite_rt::block_on(get_network_metrics(app).get_value());
    assert_eq!(distributed.len(), 7);
    let names: Vec<String> = distributed.iter().map(|metric| format!("{}_{}", metric.description.namespace, metric.description.name)).collect();
    assert!(names.contains(&"s3lite_inter_node_sent_bytes".to_string()), "{names:?}");
}
