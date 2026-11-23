//! The v2 request metrics of a node that served requests: per API and per bucket, with the latency distribution.
use crate::support::{answered, bucket_scrape, cluster, node, node_scrape, refresh};
use s3lite_config::internal::config::api;
use s3lite_iam::IamStoreSlots;
use s3lite_testkit::services_server::TestServer;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use std::sync::atomic::Ordering;

/// What the S3 front records for a few requests: a read, a missing key, a failure, a cancelled upload and one in flight.
fn serve_requests(server: &TestServer, api: &str, bucket: &str) {
    let stats = &server.app.tele.http_stats;
    stats.update_stats(api, &answered(200, 120));
    stats.update_stats(api, &answered(404, 30));
    stats.update_stats(api, &answered(503, 4_000));
    stats.update_stats(api, &answered(499, 10));
    stats.current_s3_requests.inc(api);
    let per_bucket = &server.app.tele.bucket_http_stats;
    per_bucket.update_http_stats(bucket, api, Some(&answered(200, 120)));
    per_bucket.update_http_stats(bucket, api, Some(&answered(404, 30)));
    per_bucket.update_http_stats(bucket, api, Some(&answered(503, 4_000)));
    per_bucket.update_http_stats(bucket, api, Some(&answered(499, 10)));
    per_bucket.update_http_stats(bucket, api, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cluster_endpoint_counts_the_requests_per_api_with_their_errors() {
    let server = node("metrics-traffic-api").await;
    serve_requests(&server, "GetObjectV2Traffic", "alpha");
    let exposition = cluster(&server).await;
    let api = [("api", "getobjectv2traffic")];
    assert_eq!(exposition.value("minio_s3_requests_total", &api), 4.0);
    assert_eq!(exposition.value("minio_s3_requests_errors_total", &api), 2.0);
    assert_eq!(exposition.value("minio_s3_requests_4xx_errors_total", &api), 1.0);
    assert_eq!(exposition.value("minio_s3_requests_5xx_errors_total", &api), 1.0);
    assert_eq!(exposition.value("minio_s3_requests_canceled_total", &api), 1.0);
    assert_eq!(exposition.value("minio_s3_requests_inflight_total", &api), 1.0);
    assert_eq!(exposition.kind("minio_s3_requests_total"), Some("counter"));
    assert_eq!(exposition.kind("minio_s3_requests_inflight_total"), Some("gauge"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cluster_endpoint_reports_the_rejections_the_queue_and_the_traffic_of_the_node() {
    let server = node("metrics-traffic-node").await;
    let app = server.app;
    app.tele.http_stats.rejected_requests_auth.store(2, Ordering::SeqCst);
    app.tele.http_stats.rejected_requests_time.store(3, Ordering::SeqCst);
    app.tele.http_stats.rejected_requests_header.store(4, Ordering::SeqCst);
    app.tele.http_stats.rejected_requests_invalid.store(5, Ordering::SeqCst);
    app.tele.http_stats.add_requests_in_queue(6);
    app.tele.http_stats.inc_s3_requests_incoming();
    app.tele.http_stats.inc_s3_requests_incoming();
    app.tele.conn_stats.inc_s3_input_bytes(1_000);
    app.tele.conn_stats.inc_s3_output_bytes(2_000);
    let exposition = cluster(&server).await;
    let expected = [
        ("minio_s3_requests_rejected_auth_total", 2.0),
        ("minio_s3_requests_rejected_timestamp_total", 3.0),
        ("minio_s3_requests_rejected_header_total", 4.0),
        ("minio_s3_requests_rejected_invalid_total", 5.0),
        ("minio_s3_requests_waiting_total", 6.0),
        ("minio_s3_requests_incoming_total", 2.0),
        ("minio_s3_traffic_received_bytes", 1_000.0),
        ("minio_s3_traffic_sent_bytes", 2_000.0),
    ];
    for (name, value) in expected {
        assert_eq!(exposition.value(name, &[]), value, "{name}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_incoming_requests_are_counted_since_the_last_scrape() {
    let server = node("metrics-traffic-incoming").await;
    server.app.tele.http_stats.inc_s3_requests_incoming();
    assert_eq!(cluster(&server).await.value("minio_s3_requests_incoming_total", &[]), 1.0);
    refresh(&server);
    assert_eq!(cluster(&server).await.value("minio_s3_requests_incoming_total", &[]), 0.0, "the scrape took the count");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_time_to_first_byte_of_an_api_is_a_distribution_over_the_upper_bounds() {
    let server = node("metrics-traffic-ttfb").await;
    serve_requests(&server, "GetObjectV2Ttfb", "alpha");
    let exposition = node_scrape(&server).await;
    let at = |bound: &str| exposition.value("minio_s3_requests_ttfb_seconds_distribution", &[("api", "getobjectv2ttfb"), ("le", bound)]);
    assert_eq!(at("0.050"), 2.0, "the 30ms and the 10ms request");
    assert_eq!(at("0.250"), 3.0);
    assert_eq!(at("5.000"), 4.0);
    assert_eq!(at("+Inf"), 4.0);
    assert_eq!(exposition.kind("minio_s3_requests_ttfb_seconds_distribution"), Some("gauge"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_node_endpoint_reports_the_traffic_of_the_s3_api_and_not_the_internode_traffic_of_a_single_node() {
    let server = node("metrics-traffic-network").await;
    server.app.tele.conn_stats.inc_s3_input_bytes(11);
    server.app.tele.conn_stats.inc_s3_output_bytes(22);
    server.app.tele.conn_stats.inc_internode_input_bytes(33);
    let exposition = node_scrape(&server).await;
    assert_eq!((exposition.value("minio_s3_traffic_received_bytes", &[]), exposition.value("minio_s3_traffic_sent_bytes", &[])), (11.0, 22.0));
    assert!(!exposition.has("minio_inter_node_traffic_received_bytes"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bucket_endpoint_reports_the_traffic_and_the_requests_of_each_bucket() {
    let server = node("metrics-traffic-bucket").await;
    serve_requests(&server, "GetObjectV2Bucket", "alpha");
    server.app.tele.bucket_conn_stats.inc_s3_input_bytes("alpha", 300);
    server.app.tele.bucket_conn_stats.inc_s3_output_bytes("beta", 700);
    let exposition = bucket_scrape(&server).await;
    assert_eq!(exposition.value("minio_bucket_traffic_received_bytes", &[("bucket", "alpha")]), 300.0);
    assert_eq!(exposition.value("minio_bucket_traffic_sent_bytes", &[("bucket", "beta")]), 700.0);
    assert!(exposition.find("minio_bucket_traffic_sent_bytes", &[("bucket", "alpha")]).is_none());
    let both = [("bucket", "alpha"), ("api", "getobjectv2bucket")];
    assert_eq!(exposition.value("minio_bucket_requests_total", &both), 4.0);
    assert_eq!(exposition.value("minio_bucket_requests_4xx_errors_total", &both), 1.0);
    assert_eq!(exposition.value("minio_bucket_requests_5xx_errors_total", &both), 1.0);
    assert_eq!(exposition.value("minio_bucket_requests_canceled_total", &both), 1.0);
    assert_eq!(exposition.value("minio_bucket_requests_inflight_total", &both), 1.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bucket_endpoint_reports_the_time_to_first_byte_per_bucket() {
    let server = node("metrics-traffic-bucket-ttfb").await;
    serve_requests(&server, "GetObjectV2BucketTtfb", "gamma");
    server.app.tele.bucket_conn_stats.inc_s3_input_bytes("gamma", 1);
    let exposition = bucket_scrape(&server).await;
    let at = |bound: &str| exposition.value("minio_bucket_requests_ttfb_seconds_distribution", &[("bucket", "gamma"), ("api", "getobjectv2bucketttfb"), ("le", bound)]);
    assert_eq!((at("0.050"), at("+Inf")), (2.0, 4.0));
}
