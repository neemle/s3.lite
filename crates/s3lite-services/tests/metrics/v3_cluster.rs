//! The v3 groups of the cluster and of the services of a node: health, erasure sets, configuration, IAM, usage, scanner,
//! lifecycle, replication, notifications and the log targets.
use crate::fake_target::{self, FakeTarget};
use crate::support::{Exposition, NODE_NAME, V3Scrape, node, scan_usage};
use s3lite_logger::internal::logger::message::audit;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::ObjectIO;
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

fn scrape(server: &TestServer, path: &str) -> Exposition {
    V3Scrape::of(server).scrape(path, &[]).unwrap_or_else(|| panic!("a group below {path}"))
}

async fn filled_node(tag: &str) -> TestServer {
    let server = node(tag).await;
    server.make_bucket("alpha").await;
    server.make_bucket("beta").await;
    server.put_object("alpha", "one", b"hello").await;
    server.put_object("alpha", "two", b"hello world").await;
    server.put_object("beta", "big", &[7_u8; 1_000]).await;
    scan_usage(&server).await;
    server
}

#[tokio::test(flavor = "multi_thread")]
async fn the_health_group_reports_drives_nodes_and_capacity() {
    let server = node("metrics-v3-health").await;
    let exposition = scrape(&server, "/cluster/health");
    assert_eq!(exposition.value("minio_cluster_health_drives_count", &[]), 4.0);
    assert_eq!(exposition.value("minio_cluster_health_drives_online_count", &[]), 4.0);
    assert!(!exposition.has("minio_cluster_health_drives_offline_count"));
    assert_eq!(exposition.value("minio_cluster_health_nodes_online_count", &[]), 1.0);
    let raw = exposition.value("minio_cluster_health_capacity_raw_total_bytes", &[]);
    assert!(raw > 0.0 && exposition.value("minio_cluster_health_capacity_raw_free_bytes", &[]) <= raw);
    assert_eq!(exposition.value("minio_cluster_health_capacity_usable_total_bytes", &[]), raw / 2.0);
    assert!(exposition.value("minio_cluster_health_capacity_usable_free_bytes", &[]) > 0.0);
    assert!(exposition.series.iter().all(|series| !series.labels.contains_key("server")), "cluster metrics carry no server label");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_erasure_set_group_reports_quorums_tolerances_and_health_of_each_set() {
    let server = node("metrics-v3-eset").await;
    let exposition = scrape(&server, "/cluster/erasure-set");
    let set = [("pool_id", "0"), ("set_id", "0")];
    assert_eq!(exposition.value("minio_cluster_erasure_set_overall_write_quorum", &[]), 3.0);
    assert_eq!(exposition.value("minio_cluster_erasure_set_overall_health", &[]), 1.0);
    assert_eq!(exposition.value("minio_cluster_erasure_set_read_quorum", &set), 2.0);
    assert_eq!(exposition.value("minio_cluster_erasure_set_write_quorum", &set), 3.0);
    assert_eq!(exposition.value("minio_cluster_erasure_set_online_drives_count", &set), 4.0);
    assert_eq!(exposition.value("minio_cluster_erasure_set_health", &set), 1.0);
    assert_eq!(exposition.value("minio_cluster_erasure_set_read_tolerance", &set), 2.0);
    assert_eq!(exposition.value("minio_cluster_erasure_set_write_tolerance", &set), 1.0);
    assert_eq!(exposition.value("minio_cluster_erasure_set_read_health", &set), 1.0);
    assert_eq!(exposition.value("minio_cluster_erasure_set_write_health", &set), 1.0);
    assert!(!exposition.has("minio_cluster_erasure_set_healing_drives_count"), "nothing is healing");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_config_group_reports_the_parity_of_the_storage_classes() {
    let server = node("metrics-v3-config").await;
    let exposition = scrape(&server, "/cluster/config");
    assert_eq!(exposition.value("minio_cluster_config_standard_parity", &[]), 2.0);
    assert_eq!(exposition.value("minio_cluster_config_rrs_parity", &[]), 1.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_iam_group_reports_the_sync_of_the_users_and_no_plugin() {
    let server = node("metrics-v3-iam").await;
    let exposition = scrape(&server, "/cluster/iam");
    assert!(exposition.value("minio_cluster_iam_sync_successes", &[]) >= 1.0);
    assert!(exposition.has("minio_cluster_iam_since_last_sync_millis"));
    assert_eq!(exposition.kind("minio_cluster_iam_sync_successes"), Some("counter"));
    assert!(!exposition.has("minio_cluster_iam_plugin_authn_service_total_requests_minute"), "no plugin is configured");
    assert!(!exposition.has("minio_cluster_iam_sync_failures"), "no sync failed");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_usage_groups_are_empty_before_the_first_scan() {
    let server = node("metrics-v3-nousage").await;
    assert!(scrape(&server, "/cluster/usage").series.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_usage_group_reports_the_totals_of_the_scan_and_their_distributions() {
    let server = filled_node("metrics-v3-usage").await;
    let exposition = scrape(&server, "/cluster/usage/objects");
    assert_eq!(exposition.value("minio_cluster_usage_objects_total_bytes", &[]), 1_016.0);
    assert_eq!(exposition.value("minio_cluster_usage_objects_count", &[]), 3.0);
    assert!(!exposition.has("minio_cluster_usage_objects_versions_count"), "no object has versions");
    assert_eq!(exposition.value("minio_cluster_usage_objects_buckets_count", &[]), 2.0);
    assert!(!exposition.has("minio_cluster_usage_objects_delete_markers_count"));
    assert!(exposition.value("minio_cluster_usage_objects_since_last_update_seconds", &[]) >= 0.0);
    let sizes: f64 = exposition.of("minio_cluster_usage_objects_size_distribution").iter().map(|series| series.value).sum();
    assert_eq!(sizes, 3.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bucket_usage_group_reports_the_usage_of_each_bucket() {
    let server = filled_node("metrics-v3-usage-buckets").await;
    let exposition = scrape(&server, "/cluster/usage/buckets");
    assert_eq!(exposition.value("minio_cluster_usage_buckets_total_bytes", &[("bucket", "alpha")]), 16.0);
    assert_eq!(exposition.value("minio_cluster_usage_buckets_total_bytes", &[("bucket", "beta")]), 1_000.0);
    assert_eq!(exposition.value("minio_cluster_usage_buckets_objects_count", &[("bucket", "alpha")]), 2.0);
    assert!(!exposition.has("minio_cluster_usage_buckets_quota_total_bytes"));
    let alpha_sizes: f64 = exposition.of("minio_cluster_usage_buckets_object_size_distribution").iter().filter(|series| series.labels["bucket"] == "alpha").map(|series| series.value).sum();
    assert_eq!(alpha_sizes, 2.0);
    assert!(exposition.value("minio_cluster_usage_buckets_since_last_update_seconds", &[]) >= 0.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_scanner_group_reports_what_the_scan_walked_through() {
    let server = filled_node("metrics-v3-scanner").await;
    let exposition = scrape(&server, "/scanner");
    assert!(exposition.value("minio_scanner_objects_scanned", &[]) >= 3.0);
    assert!(exposition.value("minio_scanner_directories_scanned", &[]) > 0.0);
    assert!(exposition.value("minio_scanner_bucket_scans_finished", &[]) > 0.0);
    assert!(exposition.value("minio_scanner_bucket_scans_started", &[]) >= exposition.value("minio_scanner_bucket_scans_finished", &[]));
    let idle = exposition.value("minio_scanner_last_activity_seconds", &[("server", NODE_NAME)]);
    assert!((0.0..120.0).contains(&idle), "{idle}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_lifecycle_group_reports_the_queues_of_the_node() {
    let server = node("metrics-v3-ilm").await;
    let exposition = scrape(&server, "/ilm");
    assert!(exposition.series.is_empty(), "nothing is queued and nothing was incomplete: {}", exposition.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_replication_group_reports_the_replication_of_a_node_that_replicates_nothing() {
    let server = node("metrics-v3-replication").await;
    let exposition = scrape(&server, "/replication");
    assert!(exposition.series.is_empty(), "every number is zero: {}", exposition.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_notification_group_reports_the_events_of_the_targets() {
    let server = node("metrics-v3-notification").await;
    assert!(scrape(&server, "/notification").series.is_empty(), "no event was sent");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_audit_group_reports_each_log_target_by_its_kind_and_position() {
    let system = vec![FakeTarget::http("system-hook", 2, 20, 1, true)];
    let audit = vec![FakeTarget::http("audit-hook", 5, 50, 4, true), FakeTarget::kafka("audit-kafka", 0, 7, 0)];
    let (server, _alone) = fake_target::node_with_targets("metrics-v3-audit", system, audit).await;
    let exposition = scrape(&server, "/audit");
    assert_eq!(exposition.value("minio_audit_total_messages", &[("target_id", "audit_http_1")]), 50.0);
    assert_eq!(exposition.value("minio_audit_failed_messages", &[("target_id", "audit_http_1")]), 4.0);
    assert_eq!(exposition.value("minio_audit_target_queue_length", &[("target_id", "audit_http_1")]), 5.0);
    assert_eq!(exposition.value("minio_audit_total_messages", &[("target_id", "audit_kafka_0")]), 7.0);
    assert_eq!(exposition.value("minio_audit_total_messages", &[("target_id", "sys_http_0")]), 20.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_webhook_group_reports_every_log_target_by_name_and_endpoint() {
    let system = vec![FakeTarget::http("system-hook", 2, 20, 1, true)];
    let (server, _alone) = fake_target::node_with_targets("metrics-v3-webhook", system, vec![FakeTarget::http("audit-hook", 5, 50, 4, true)]).await;
    let exposition = scrape(&server, "/logger/webhook");
    let hook = [("name", "audit-hook"), ("endpoint", "http://audit-hook.example.com/log")];
    assert_eq!(exposition.value("minio_logger_webhook_total_messages", &hook), 50.0);
    assert_eq!(exposition.value("minio_logger_webhook_failed_messages", &hook), 4.0);
    assert_eq!(exposition.value("minio_logger_webhook_queue_length", &hook), 5.0);
    assert_eq!(exposition.value("minio_logger_webhook_total_messages", &[("name", "system-hook")]), 20.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn no_log_target_is_no_audit_or_webhook_series() {
    let (server, _alone) = fake_target::node_with_targets("metrics-v3-no-targets", Vec::new(), Vec::new()).await;
    assert!(scrape(&server, "/audit").series.is_empty());
    assert!(scrape(&server, "/logger").series.is_empty());
}
