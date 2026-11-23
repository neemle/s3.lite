//! The v2 usage metrics once the scanner has measured the namespace of a node that holds some buckets and objects.
use crate::support::{
    Exposition, V3Scrape, bucket_scrape, cluster, node, refresh, scan_usage, store_raw_usage,
    store_usage,
};
use s3lite_metrics::lowered_metrics::DataUsageInfoTiers;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::{BucketVersioningQueries, ObjectIO};
use s3lite_site_repl::site_replication::site_replication_system;
use s3lite_testkit::services_server::TestServer;
use s3lite_tier::TierSlot;
use s3lite_types::reloc::usage_cache::{AllTierStats, TierStats};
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
use s3lite_services::admin_types::TierConfig;

async fn filled_node(tag: &str) -> TestServer {
    let server = node(tag).await;
    server.make_bucket("alpha").await;
    server.make_bucket("beta").await;
    server.put_object("alpha", "one", b"hello").await;
    server.put_object("alpha", "two", b"hello world").await;
    server.put_object("beta", "big", &[7_u8; 1_000]).await;
    scan_usage(&server).await;
    refresh(&server);
    server
}

fn total(exposition: &Exposition, name: &str) -> f64 {
    exposition.of(name).iter().map(|series| series.value).sum()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cluster_endpoint_reports_what_the_scan_found_in_all_buckets() {
    let server = filled_node("metrics-usage-cluster").await;
    let exposition = cluster(&server).await;
    assert_eq!(exposition.value("minio_cluster_usage_total_bytes", &[]), 1_016.0);
    assert_eq!(exposition.value("minio_cluster_usage_object_total", &[]), 3.0);
    assert_eq!(exposition.value("minio_cluster_usage_version_total", &[]), 0.0, "the scan counts the versions of versioned objects only");
    assert_eq!(exposition.value("minio_cluster_usage_deletemarker_total", &[]), 0.0);
    assert_eq!(exposition.value("minio_cluster_bucket_total", &[]), 2.0);
    assert!(exposition.value("minio_usage_last_activity_nano_seconds", &[]) > 0.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cluster_endpoint_reports_the_distribution_of_the_object_sizes_and_the_version_counts() {
    let server = filled_node("metrics-usage-distribution").await;
    let exposition = cluster(&server).await;
    assert_eq!(total(&exposition, "minio_cluster_objects_size_distribution"), 3.0, "every object is in one size range");
    assert_eq!(total(&exposition, "minio_cluster_objects_version_distribution"), 3.0);
    assert!(exposition.of("minio_cluster_objects_size_distribution").iter().all(|series| series.labels.contains_key("range")));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bucket_endpoint_reports_the_usage_of_each_bucket() {
    let server = filled_node("metrics-usage-bucket").await;
    let exposition = bucket_scrape(&server).await;
    assert_eq!(exposition.value("minio_bucket_usage_total_bytes", &[("bucket", "alpha")]), 16.0);
    assert_eq!(exposition.value("minio_bucket_usage_total_bytes", &[("bucket", "beta")]), 1_000.0);
    assert_eq!(exposition.value("minio_bucket_usage_object_total", &[("bucket", "alpha")]), 2.0);
    assert_eq!(exposition.value("minio_bucket_usage_object_total", &[("bucket", "beta")]), 1.0);
    assert_eq!(exposition.value("minio_bucket_usage_version_total", &[("bucket", "alpha")]), 0.0);
    assert_eq!(exposition.value("minio_bucket_usage_deletemarker_total", &[("bucket", "alpha")]), 0.0);
    assert!(exposition.value("minio_bucket_usage_last_activity_nano_seconds", &[]) > 0.0);
    assert!(!exposition.has("minio_bucket_quota_total_bytes"), "no bucket has a quota");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bucket_endpoint_reports_the_distributions_of_each_bucket() {
    let server = filled_node("metrics-usage-bucket-distribution").await;
    let exposition = bucket_scrape(&server).await;
    let in_bucket = |name: &str, bucket: &str| -> f64 { exposition.of(name).iter().filter(|series| series.labels["bucket"] == bucket).map(|series| series.value).sum() };
    assert_eq!(in_bucket("minio_bucket_objects_size_distribution", "alpha"), 2.0);
    assert_eq!(in_bucket("minio_bucket_objects_size_distribution", "beta"), 1.0);
    assert_eq!(in_bucket("minio_bucket_objects_version_distribution", "alpha"), 2.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bucket_endpoint_reports_the_replication_of_a_bucket_that_replicates_nothing() {
    let server = filled_node("metrics-usage-bucket-replication").await;
    let exposition = bucket_scrape(&server).await;
    let replica = [("bucket", "alpha")];
    assert_eq!(exposition.value("minio_bucket_replication_received_bytes", &replica), 0.0);
    assert_eq!(exposition.value("minio_bucket_replication_received_count", &replica), 0.0);
    assert_eq!(exposition.value("minio_bucket_replication_proxied_get_requests_total", &replica), 0.0);
    assert_eq!(exposition.value("minio_bucket_replication_proxied_get_requests_failures", &[]), 0.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cluster_endpoint_reports_what_was_moved_to_each_tier() {
    let server = node("metrics-usage-tier").await;
    server.make_bucket("alpha").await;
    server.put_object("alpha", "one", b"hello").await;
    let mut usage = scan_usage(&server).await;
    let mut stats = AllTierStats::default();
    stats.tiers.insert("COLD".to_string(), TierStats { total_size: 4_096, num_versions: 3, num_objects: 2 });
    usage.tier_stats = Some(stats.into());
    store_usage(&server, &usage).await;
    assert!(!cluster(&server).await.has("minio_cluster_ilm_transitioned_bytes"), "no tier is configured yet");
    server.app.tiers.tier_config_mgr.concrete_manager().tiers.write().insert("COLD".to_string(), TierConfig { name: "COLD".to_string(), ..Default::default() });
    refresh(&server);
    let exposition = cluster(&server).await;
    assert_eq!(exposition.value("minio_cluster_ilm_transitioned_bytes", &[("tier", "COLD")]), 4_096.0);
    assert_eq!(exposition.value("minio_cluster_ilm_transitioned_objects", &[("tier", "COLD")]), 2.0);
    assert_eq!(exposition.value("minio_cluster_ilm_transitioned_versions", &[("tier", "COLD")]), 3.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unreadable_usage_file_leaves_the_usage_metrics_out() {
    let server = node("metrics-usage-corrupt").await;
    store_raw_usage(&server, b"{ this is not the usage").await;
    let cluster_scrape = cluster(&server).await;
    assert!(!cluster_scrape.has("minio_cluster_usage_total_bytes") && !cluster_scrape.has("minio_usage_last_activity_nano_seconds"));
    assert!(!bucket_scrape(&server).await.has("minio_bucket_usage_total_bytes"));
    assert_eq!(cluster_scrape.value("minio_cluster_drive_total", &[]), 4.0, "the rest of the node is reported");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unreadable_usage_file_leaves_the_tier_metrics_out_too() {
    let server = node("metrics-usage-corrupt-tier").await;
    store_raw_usage(&server, b"not json").await;
    server.app.tiers.tier_config_mgr.concrete_manager().tiers.write().insert("COLD".to_string(), TierConfig { name: "COLD".to_string(), ..Default::default() });
    refresh(&server);
    assert!(!cluster(&server).await.has("minio_cluster_ilm_transitioned_bytes"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tier_that_nothing_moved_to_has_no_tier_metrics() {
    let server = node("metrics-usage-tier-idle").await;
    server.make_bucket("alpha").await;
    scan_usage(&server).await;
    server.app.tiers.tier_config_mgr.concrete_manager().tiers.write().insert("COLD".to_string(), TierConfig { name: "COLD".to_string(), ..Default::default() });
    refresh(&server);
    assert!(!cluster(&server).await.has("minio_cluster_ilm_transitioned_bytes"));
}

#[tokio::test(flavor = "multi_thread")]
async fn under_site_replication_the_bucket_endpoint_leaves_the_bucket_replication_out() {
    let server = node("metrics-usage-site").await;
    server.make_bucket("alpha").await;
    server.put_object("alpha", "one", b"hello").await;
    scan_usage(&server).await;
    *site_replication_system(&server.app.repl).enabled.write() = true;
    refresh(&server);
    let exposition = bucket_scrape(&server).await;
    assert_eq!(exposition.value("minio_bucket_usage_object_total", &[("bucket", "alpha")]), 1.0);
    assert!(!exposition.has("minio_bucket_replication_received_bytes"));
    let site = cluster(&server).await;
    assert_eq!(site.value("minio_cluster_replication_received_bytes", &[]), 0.0);
    assert_eq!(site.value("minio_cluster_replication_received_count", &[]), 0.0);
    assert_eq!(site.value("minio_cluster_replication_proxied_get_requests_total", &[]), 0.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bucket_the_scan_found_but_that_is_gone_is_reported_without_quota_by_the_v3_usage_group() {
    let server = node("metrics-usage-ghost").await;
    server.make_bucket("alpha").await;
    server.put_object("alpha", "one", b"hello").await;
    let mut usage = scan_usage(&server).await;
    usage.buckets_usage.insert("ghost".to_string(), usage.buckets_usage["alpha"].clone());
    store_usage(&server, &usage).await;
    let exposition = V3Scrape::of(&server).scrape("/cluster/usage/buckets", &[]).expect("the group");
    assert!(exposition.find("minio_cluster_usage_buckets_total_bytes", &[("bucket", "alpha")]).is_some());
    assert!(exposition.find("minio_cluster_usage_buckets_total_bytes", &[("bucket", "ghost")]).is_some());
    assert!(!exposition.has("minio_cluster_usage_buckets_quota_total_bytes"));
}
