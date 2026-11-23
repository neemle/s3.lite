//! The v3 request groups (`/api/requests`, `/bucket/api`, `/bucket/replication`) and how the groups are found by path.
use crate::support::{V3Scrape, answered, cluster, node, scan_usage};
use s3lite_config::internal::config::api;
use s3lite_iam::IamStoreSlots;
use s3lite_metrics::new_metric_groups;
use s3lite_metrics::metrics_v3_types::metric_type_string;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_replication::GET_OBJECT_API;
use s3lite_service_core::cmd::{BucketVersioningQueries, CollectorPath, ObjectIO};
use s3lite_service_core::cmd::hub_ports::{ReplicationNodeQueueStats, ReplicationStatsUpdates};
use s3lite_site_repl::site_replication::site_replication_system;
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
async fn the_request_group_counts_the_requests_per_api_name_with_the_type_of_the_api() {
    let server = node("metrics-v3-requests").await;
    serve_requests(&server, "GetObjectV3", "alpha");
    let exposition = V3Scrape::of(&server).scrape("/api/requests", &[]).expect("the request group");
    let api = [("name", "GetObjectV3"), ("type", "s3")];
    assert_eq!(exposition.value("minio_api_requests_total", &api), 4.0);
    assert_eq!(exposition.value("minio_api_requests_errors_total", &api), 2.0);
    assert_eq!(exposition.value("minio_api_requests_4xx_errors_total", &api), 1.0);
    assert_eq!(exposition.value("minio_api_requests_5xx_errors_total", &api), 1.0);
    assert_eq!(exposition.value("minio_api_requests_canceled_total", &api), 1.0);
    assert_eq!(exposition.value("minio_api_requests_inflight_total", &api), 1.0);
    assert_eq!(exposition.kind("minio_api_requests_total"), Some("counter"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_request_group_reports_the_rejections_the_queue_and_the_traffic() {
    let server = node("metrics-v3-requests-node").await;
    let stats = &server.app.tele.http_stats;
    stats.rejected_requests_auth.store(2, std::sync::atomic::Ordering::SeqCst);
    stats.rejected_requests_time.store(3, std::sync::atomic::Ordering::SeqCst);
    stats.rejected_requests_header.store(4, std::sync::atomic::Ordering::SeqCst);
    stats.rejected_requests_invalid.store(5, std::sync::atomic::Ordering::SeqCst);
    stats.add_requests_in_queue(6);
    stats.inc_s3_requests_incoming();
    server.app.tele.conn_stats.inc_s3_input_bytes(1_000);
    server.app.tele.conn_stats.inc_s3_output_bytes(2_000);
    let exposition = V3Scrape::of(&server).scrape("/api/requests", &[]).expect("the request group");
    let s3 = [("type", "s3")];
    for (name, value) in [("rejected_auth_total", 2.0), ("rejected_timestamp_total", 3.0), ("rejected_header_total", 4.0), ("rejected_invalid_total", 5.0), ("waiting_total", 6.0), ("incoming_total", 1.0), ("traffic_received_bytes", 1_000.0), ("traffic_sent_bytes", 2_000.0)] {
        assert_eq!(exposition.value(&format!("minio_api_requests_{name}"), &s3), value, "{name}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_request_group_reports_the_time_to_first_byte_as_a_distribution() {
    let server = node("metrics-v3-requests-ttfb").await;
    serve_requests(&server, "GetObjectV3Ttfb", "alpha");
    let exposition = V3Scrape::of(&server).scrape("/api/requests", &[]).expect("the request group");
    let at = |bound: &str| exposition.value("minio_api_requests_ttfb_seconds_distribution", &[("name", "GetObjectV3Ttfb"), ("type", "s3"), ("le", bound)]);
    assert_eq!((at("0.050"), at("0.250"), at("+Inf")), (2.0, 3.0, 4.0));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bucket_request_group_reports_only_the_buckets_asked_for() {
    let server = node("metrics-v3-bucket-api").await;
    serve_requests(&server, "GetObjectV3Bucket", "alpha");
    server.app.tele.bucket_http_stats.update_http_stats("beta", "GetObjectV3Bucket", Some(&answered(200, 5)));
    server.app.tele.bucket_conn_stats.inc_s3_input_bytes("alpha", 300);
    server.app.tele.bucket_conn_stats.inc_s3_output_bytes("alpha", 900);
    server.app.tele.bucket_conn_stats.inc_s3_input_bytes("beta", 1);
    let exposition = V3Scrape::of(&server).scrape("/bucket/api", &["alpha"]).expect("the bucket request group");
    let api = [("bucket", "alpha"), ("name", "GetObjectV3Bucket"), ("type", "s3")];
    assert_eq!(exposition.value("minio_bucket_api_total", &api), 4.0);
    assert_eq!(exposition.value("minio_bucket_api_4xx_errors_total", &api), 1.0);
    assert_eq!(exposition.value("minio_bucket_api_5xx_errors_total", &api), 1.0);
    assert_eq!(exposition.value("minio_bucket_api_canceled_total", &api), 1.0);
    assert_eq!(exposition.value("minio_bucket_api_inflight_total", &api), 1.0);
    assert!(exposition.series.iter().all(|series| series.labels["bucket"] == "alpha"), "beta was not asked for");
    let at = |bound: &str| exposition.value("minio_bucket_api_ttfb_seconds_distribution", &[("bucket", "alpha"), ("name", "GetObjectV3Bucket"), ("le", bound)]);
    assert_eq!((at("0.050"), at("+Inf")), (2.0, 4.0));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bucket_request_group_names_the_bytes_a_bucket_received_as_traffic_sent_like_upstream() {
    let server = node("metrics-v3-bucket-traffic").await;
    server.app.tele.bucket_conn_stats.inc_s3_input_bytes("alpha", 300);
    server.app.tele.bucket_conn_stats.inc_s3_output_bytes("alpha", 900);
    let exposition = V3Scrape::of(&server).scrape("/bucket/api", &["alpha"]).expect("the bucket request group");
    let alpha = [("bucket", "alpha"), ("type", "s3")];
    assert_eq!(exposition.value("minio_bucket_api_traffic_sent_bytes", &alpha), 300.0);
    assert_eq!(exposition.value("minio_bucket_api_traffic_received_bytes", &alpha), 900.0);
    assert_eq!(exposition.help("minio_bucket_api_traffic_sent_bytes"), Some("Total number of bytes received for a bucket"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_group_without_buckets_is_not_scraped() {
    let server = node("metrics-v3-bucket-none").await;
    serve_requests(&server, "GetObjectV3None", "alpha");
    assert!(V3Scrape::of(&server).scrape("/bucket/api", &[]).is_none());
    assert!(V3Scrape::of(&server).scrape("/bucket", &[]).is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bucket_replication_group_reports_nothing_for_a_bucket_that_replicates_nothing() {
    let server = node("metrics-v3-bucket-replication").await;
    server.make_bucket("alpha").await;
    server.put_object("alpha", "one", b"hello").await;
    scan_usage(&server).await;
    let stats = server.app.repl.replication_stats.clone().expect("replication statistics");
    stats.update_replica_stat("alpha", 700);
    stats.inc_proxy("alpha", GET_OBJECT_API, false);
    let exposition = V3Scrape::of(&server).scrape("/bucket/replication", &["alpha"]).expect("the bucket replication group");
    assert!(exposition.series.is_empty(), "no target of alpha has seen replication: {}", exposition.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bucket_replication_group_is_silent_under_site_replication() {
    let server = node("metrics-v3-bucket-site").await;
    *site_replication_system(&server.app.repl).enabled.write() = true;
    let exposition = V3Scrape::of(&server).scrape("/bucket/replication", &["alpha"]).expect("the bucket replication group");
    assert!(exposition.series.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_path_selects_the_groups_below_it_and_only_those() {
    let server = node("metrics-v3-paths").await;
    let v3 = V3Scrape::of(&server);
    let everything = v3.scrape("/", &["alpha"]).expect("every group");
    assert!(everything.has("minio_cluster_health_drives_count") && everything.has("minio_system_drive_count") && everything.has("minio_system_memory_total"));
    let cluster = v3.scrape("/cluster", &[]).expect("the cluster groups");
    assert!(cluster.has("minio_cluster_health_drives_count") && cluster.has("minio_cluster_config_standard_parity"));
    assert!(!cluster.has("minio_system_drive_count"));
    let one = v3.scrape("/cluster/config", &[]).expect("the config group");
    assert!(one.has("minio_cluster_config_standard_parity") && !one.has("minio_cluster_health_drives_count"));
    assert!(v3.scrape("/clust", &[]).is_none(), "a path is matched by whole components");
    assert!(v3.scrape("/nothing/here", &[]).is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn every_group_is_registered_under_a_collector_path_of_its_own() {
    let server = node("metrics-v3-registry").await;
    let collection = new_metric_groups(server.app);
    assert_eq!(collection.collector_paths.len(), 20);
    let mut paths: Vec<&str> = collection.collector_paths.iter().map(|path| path.0).collect();
    let sorted = { let mut sorted = paths.clone(); sorted.sort(); sorted };
    assert_eq!(paths, sorted, "the paths are kept in order");
    paths.dedup();
    assert_eq!(paths.len(), 20);
    assert_eq!(collection.bucket_mg_map.len(), 2);
    assert_eq!(collection.mg_map.len() + collection.bucket_mg_map.len(), 20);
    assert_eq!(collection.mg_gatherers.len(), 20);
    for path in &collection.collector_paths {
        let group = collection.mg_map.get(path).or_else(|| collection.bucket_mg_map.get(path)).expect("a group");
        assert_eq!(collection.bucket_mg_map.contains_key(path), path.0.starts_with("/bucket/"), "{}", path.0);
        assert!(!group.descriptors.is_empty());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_groups_below_the_cluster_path_carry_no_server_label_and_the_others_carry_it() {
    let server = node("metrics-v3-labels").await;
    let collection = new_metric_groups(server.app);
    for path in &collection.collector_paths {
        let group = collection.mg_map.get(path).or_else(|| collection.bucket_mg_map.get(path)).expect("a group");
        assert_eq!(group.extra_labels.contains_key("server"), !path.0.starts_with("/cluster"), "{}", path.0);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_name_of_a_metric_of_a_group_is_its_prefix_and_its_name() {
    let server = node("metrics-v3-fqn").await;
    let collection = new_metric_groups(server.app);
    let group = &collection.mg_map[&CollectorPath("/cluster/config")];
    assert_eq!(group.metric_fqn("standard_parity"), "minio_cluster_config_standard_parity");
    assert_eq!(group.metric_fqn("no_such_metric"), "");
    assert_eq!(metric_type_string(group.descriptors[0].type_), "gauge");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_that_only_received_or_only_sent_reports_that_direction_only() {
    let server = node("metrics-v3-bucket-direction").await;
    server.app.tele.bucket_conn_stats.inc_s3_input_bytes("received-only", 10);
    server.app.tele.bucket_conn_stats.inc_s3_output_bytes("sent-only", 20);
    let exposition = V3Scrape::of(&server).scrape("/bucket/api", &["received-only", "sent-only"]).expect("the bucket group");
    assert_eq!(exposition.value("minio_bucket_api_traffic_sent_bytes", &[("bucket", "received-only")]), 10.0);
    assert!(exposition.find("minio_bucket_api_traffic_received_bytes", &[("bucket", "received-only")]).is_none());
    assert_eq!(exposition.value("minio_bucket_api_traffic_received_bytes", &[("bucket", "sent-only")]), 20.0);
    assert!(exposition.find("minio_bucket_api_traffic_sent_bytes", &[("bucket", "sent-only")]).is_none());
}
