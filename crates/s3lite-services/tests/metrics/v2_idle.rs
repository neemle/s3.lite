//! The v2 cluster and node endpoints of a node that serves nothing yet: capacity, drives, health, process and software.
use crate::support::{Exposition, NODE_NAME, bucket_scrape, cluster, drives_of, node, node_scrape, refresh};
use s3lite_config::internal::config::api;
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

#[tokio::test(flavor = "multi_thread")]
async fn the_cluster_endpoint_reports_the_capacity_the_drives_and_the_health_of_the_cluster() {
    let server = node("metrics-v2-cluster").await;
    let exposition = cluster(&server).await;
    let raw_total = exposition.value("minio_cluster_capacity_raw_total_bytes", &[]);
    assert!(raw_total > 0.0 && exposition.value("minio_cluster_capacity_raw_free_bytes", &[]) <= raw_total);
    assert_eq!(exposition.value("minio_cluster_capacity_usable_total_bytes", &[]), raw_total / 2.0, "four drives with two parity shards keep half of the raw capacity");
    assert!(exposition.value("minio_cluster_capacity_usable_free_bytes", &[]) > 0.0);
    assert_eq!(exposition.value("minio_cluster_drive_total", &[]), 4.0);
    assert_eq!(exposition.value("minio_cluster_drive_online_total", &[]), 4.0);
    assert_eq!(exposition.value("minio_cluster_drive_offline_total", &[]), 0.0);
    assert_eq!(exposition.value("minio_cluster_nodes_online_total", &[]), 1.0);
    assert_eq!(exposition.value("minio_cluster_nodes_offline_total", &[]), 0.0);
    assert_eq!(exposition.value("minio_cluster_health_status", &[]), 1.0);
    assert_eq!(exposition.value("minio_cluster_write_quorum", &[]), 3.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cluster_endpoint_reports_the_erasure_set_of_the_pool() {
    let server = node("metrics-v2-eset").await;
    let exposition = cluster(&server).await;
    let set = [("pool", "0"), ("set", "0")];
    assert_eq!(exposition.value("minio_cluster_health_erasure_set_read_quorum", &set), 2.0);
    assert_eq!(exposition.value("minio_cluster_health_erasure_set_write_quorum", &set), 3.0);
    assert_eq!(exposition.value("minio_cluster_health_erasure_set_online_drives", &set), 4.0);
    assert_eq!(exposition.value("minio_cluster_health_erasure_set_healing_drives", &set), 0.0);
    assert_eq!(exposition.value("minio_cluster_health_erasure_set_status", &set), 1.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_pools_are_two_erasure_sets_of_the_health_metrics() {
    let server = TestServer::start_pools("metrics-v2-pools", 2).await;
    let exposition = cluster(&server).await;
    assert_eq!(exposition.value("minio_cluster_drive_total", &[]), 8.0);
    assert_eq!(exposition.of("minio_cluster_health_erasure_set_status").len(), 2);
    assert_eq!(exposition.value("minio_cluster_health_erasure_set_status", &[("pool", "1"), ("set", "0")]), 1.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cluster_endpoint_describes_its_metrics() {
    let server = node("metrics-v2-help").await;
    let exposition = cluster(&server).await;
    assert_eq!(exposition.help("minio_cluster_health_status"), Some("Get current cluster health status"));
    assert_eq!(exposition.kind("minio_cluster_health_status"), Some("gauge"));
    assert_eq!(exposition.kind("minio_node_process_cpu_total_seconds"), Some("counter"));
    assert_eq!(exposition.help("minio_cluster_drive_total"), Some("Total drives in this cluster"));
    assert!(exposition.series.iter().all(|series| series.labels.get("server").map(String::as_str) == Some(NODE_NAME)), "every series of the cluster scrape carries the server label");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cluster_endpoint_reports_the_software_and_the_process() {
    let server = node("metrics-v2-process").await;
    let exposition = cluster(&server).await;
    let version = exposition.of("minio_software_version_info");
    assert_eq!(version.len(), 1);
    assert!(!version[0].labels["version"].is_empty());
    assert!(!exposition.of("minio_software_commit_info")[0].labels["commit"].is_empty());
    assert!(exposition.value("minio_node_file_descriptor_open_total", &[]) > 0.0);
    assert!(exposition.value("minio_node_file_descriptor_limit_total", &[]) > 0.0);
    assert!(exposition.value("minio_node_go_routine_total", &[]) >= 1.0);
    assert!(exposition.value("minio_node_process_starttime_seconds", &[]) > 1_000_000_000.0);
    assert!(exposition.value("minio_node_syscall_read_total", &[]) > 0.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_resident_and_the_virtual_memory_of_the_process_are_two_series() {
    let server = node("metrics-v2-memory").await;
    let exposition = cluster(&server).await;
    let resident = exposition.of("minio_node_process_resident_memory_bytes");
    let virtual_memory = exposition.of("minio_node_process_virtual_memory_bytes");
    assert_eq!((resident.len(), virtual_memory.len()), (1, 1), "one series each, not two samples of one series");
    assert!(virtual_memory[0].value >= resident[0].value);
    assert_eq!(exposition.help("minio_node_process_virtual_memory_bytes"), Some("Virtual memory size in bytes"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_that_served_nothing_reports_its_request_counters_at_zero() {
    let server = node("metrics-v2-zero").await;
    let exposition = cluster(&server).await;
    for name in ["minio_s3_requests_incoming_total", "minio_s3_requests_waiting_total", "minio_s3_requests_rejected_auth_total", "minio_s3_requests_rejected_header_total", "minio_s3_requests_rejected_timestamp_total", "minio_s3_requests_rejected_invalid_total", "minio_s3_traffic_sent_bytes", "minio_s3_traffic_received_bytes"] {
        assert_eq!(exposition.value(name, &[]), 0.0, "{name}");
    }
    assert!(exposition.of("minio_s3_requests_total").is_empty(), "no API was called");
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_about_usage_is_reported_before_the_first_scan() {
    let server = node("metrics-v2-nousage").await;
    let exposition = cluster(&server).await;
    assert!(!exposition.has("minio_cluster_usage_total_bytes") && !exposition.has("minio_usage_last_activity_nano_seconds"));
    assert!(!bucket_scrape(&server).await.has("minio_bucket_usage_total_bytes"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_node_endpoint_reports_each_drive_of_the_node() {
    let server = node("metrics-v2-node").await;
    let exposition = node_scrape(&server).await;
    let drives = drives_of(&exposition, "minio_node_drive_total_bytes", "drive");
    assert_eq!(drives.len(), 4);
    for metric in ["minio_node_drive_used_bytes", "minio_node_drive_free_bytes", "minio_node_drive_free_inodes", "minio_node_drive_errors_timeout", "minio_node_drive_errors_ioerror", "minio_node_drive_errors_availability", "minio_node_drive_io_waiting"] {
        assert_eq!(drives_of(&exposition, metric, "drive"), drives, "{metric}");
    }
    assert_eq!(exposition.value("minio_node_drive_total", &[]), 4.0);
    assert_eq!(exposition.value("minio_node_drive_online_total", &[]), 4.0);
    assert_eq!(exposition.value("minio_node_drive_offline_total", &[]), 0.0);
    assert!(exposition.series.iter().filter(|series| series.name == "minio_node_drive_total_bytes").all(|series| series.value > 0.0));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_node_endpoint_reports_the_latency_of_the_storage_calls_of_each_drive() {
    let server = node("metrics-v2-latency").await;
    server.make_bucket("alpha").await;
    server.put_object("alpha", "one", b"hello").await;
    let exposition = node_scrape(&server).await;
    let apis: std::collections::BTreeSet<&str> = exposition.of("minio_node_drive_latency_us").iter().map(|series| series.labels["api"].as_str()).collect();
    assert!(apis.contains("storage.WriteAll") && apis.contains("storage.RenameData"), "{apis:?}");
    assert!(apis.iter().all(|api| api.starts_with("storage.")));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_node_endpoint_reports_the_parity_and_the_idle_replication_of_the_node() {
    let server = node("metrics-v2-parity").await;
    let exposition = node_scrape(&server).await;
    assert_eq!(exposition.value("minio_node_storage_class_standard_parity", &[]), 2.0);
    assert_eq!(exposition.value("minio_node_storage_class_rrs_parity", &[]), 1.0);
    for name in ["current_active_workers", "average_active_workers", "max_active_workers", "last_minute_queued_count", "last_minute_queued_bytes", "average_queued_count", "average_queued_bytes", "max_queued_count", "max_queued_bytes", "current_transfer_rate", "average_transfer_rate", "max_transfer_rate", "recent_backlog_count", "mrf_dropped_operations_total", "mrf_dropped_bytes_total"] {
        assert_eq!(node_replication(&exposition, name), 0.0, "{name}");
    }
}

fn node_replication(exposition: &Exposition, name: &str) -> f64 {
    exposition.value(&format!("minio_node_replication_{name}"), &[])
}

#[tokio::test(flavor = "multi_thread")]
async fn the_node_endpoint_adds_the_metrics_of_the_process() {
    let server = node("metrics-v2-node-process").await;
    let exposition = node_scrape(&server).await;
    assert!(exposition.value("minio_process_open_fds", &[]) > 0.0);
    assert!(exposition.value("minio_process_resident_memory_bytes", &[]) > 0.0);
    assert!(exposition.value("minio_process_virtual_memory_bytes", &[]) > 0.0);
    assert!(exposition.value("minio_process_start_time_seconds", &[]) > 1_000_000_000.0);
    assert!(exposition.has("minio_process_cpu_seconds_total") && exposition.has("minio_process_max_fds") && exposition.has("minio_process_threads"));
    assert!(exposition.has("minio_software_version_info"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_scrape_serves_the_values_its_groups_cached_until_the_collectors_are_rebuilt() {
    let server = node("metrics-v2-cache").await;
    let before = cluster(&server).await;
    assert_eq!(before.value("minio_cluster_drive_total", &[]), 4.0);
    server.app.tele.http_stats.add_requests_in_queue(5);
    assert_eq!(cluster(&server).await.value("minio_s3_requests_waiting_total", &[]), 0.0, "the cached value of the group");
    refresh(&server);
    assert_eq!(cluster(&server).await.value("minio_s3_requests_waiting_total", &[]), 5.0);
}
