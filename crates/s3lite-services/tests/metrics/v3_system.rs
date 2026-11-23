//! The v3 groups of the system: drives, memory, CPU, process and the internode network of a node.
use crate::support::{Exposition, NODE_NAME, V3Scrape, drives_of, node};
use s3lite_iam::{AuthPorts, IamStoreSlots};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_rpc_client::env::RpcClientHost;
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
use std::sync::atomic::Ordering;

fn scrape(server: &TestServer, path: &str) -> Exposition {
    V3Scrape::of(server).scrape(path, &[]).unwrap_or_else(|| panic!("a group below {path}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_drive_group_reports_every_drive_with_its_position_in_the_deployment() {
    let server = node("metrics-v3-drive").await;
    let exposition = scrape(&server, "/system/drive");
    let drives = drives_of(&exposition, "minio_system_drive_health", "drive");
    assert_eq!(drives.len(), 4);
    for (index, series) in exposition.of("minio_system_drive_health").iter().enumerate() {
        assert_eq!(series.value, 1.0, "a healthy drive reports 1");
        assert_eq!((series.labels["pool_index"].as_str(), series.labels["set_index"].as_str()), ("0", "0"));
        assert!(series.labels["drive_index"].parse::<usize>().unwrap() < 4, "drive {index}");
        assert_eq!(series.labels["server"], NODE_NAME);
    }
    for metric in ["minio_system_drive_used_bytes", "minio_system_drive_free_bytes", "minio_system_drive_total_bytes", "minio_system_drive_used_inodes", "minio_system_drive_free_inodes", "minio_system_drive_total_inodes"] {
        assert_eq!(drives_of(&exposition, metric, "drive"), drives, "{metric}");
    }
    assert_eq!(exposition.value("minio_system_drive_count", &[]), 4.0);
    assert_eq!(exposition.value("minio_system_drive_online_count", &[]), 4.0);
    assert!(!exposition.has("minio_system_drive_offline_count"), "no drive is offline");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_drive_group_reports_the_storage_calls_of_the_drives_and_their_error_counters() {
    let server = node("metrics-v3-drive-api").await;
    server.make_bucket("alpha").await;
    server.put_object("alpha", "one", b"hello").await;
    let exposition = scrape(&server, "/system/drive");
    let apis: std::collections::BTreeSet<&str> = exposition.of("minio_system_drive_api_latency_micros").iter().map(|series| series.labels["api"].as_str()).collect();
    assert!(apis.contains("storage.WriteAll") && apis.contains("storage.RenameData"), "{apis:?}");
    assert!(!exposition.has("minio_system_drive_timeout_errors_total"), "nothing failed");
    assert_eq!(exposition.kind("minio_system_drive_api_latency_micros"), Some("gauge"));
    assert_eq!(exposition.help("minio_system_drive_count"), Some("Count of all drives"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_memory_group_reports_the_memory_of_the_host() {
    let server = node("metrics-v3-memory").await;
    let exposition = scrape(&server, "/system/memory");
    let total = exposition.value("minio_system_memory_total", &[]);
    assert!(total > 0.0);
    let used = exposition.value("minio_system_memory_used", &[]);
    assert!(used > 0.0 && used <= total);
    let percentage = exposition.value("minio_system_memory_used_perc", &[]);
    assert!(percentage > 0.0 && percentage <= 100.0 && (percentage - used * 100.0 / total).abs() < 0.01);
    for name in ["free", "available", "cache"] {
        assert!(exposition.has(&format!("minio_system_memory_{name}")), "{name}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cpu_group_reports_the_load_and_the_shares_of_the_time() {
    let server = node("metrics-v3-cpu").await;
    let exposition = scrape(&server, "/system/cpu");
    assert!(exposition.has("minio_system_cpu_load") && exposition.has("minio_system_cpu_load_perc"));
    assert!(exposition.has("minio_system_cpu_user") && exposition.has("minio_system_cpu_system"));
    assert!(exposition.value("minio_system_cpu_load_perc", &[]) >= 0.0);
    assert!(!exposition.has("minio_system_cpu_avg_idle"), "the averages come from the collection loop of the resource metrics, which is not running");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_process_group_reports_the_process_of_the_node() {
    let server = node("metrics-v3-process").await;
    let exposition = scrape(&server, "/system/process");
    for name in ["cpu_total_seconds", "file_descriptor_open_total", "file_descriptor_limit_total", "resident_memory_bytes", "virtual_memory_bytes", "start_time_seconds", "syscall_read_total", "io_rchar_bytes", "go_routine_total"] {
        assert!(exposition.value(&format!("minio_system_process_{name}"), &[]) > 0.0, "{name}");
    }
    assert!(exposition.value("minio_system_process_uptime_seconds", &[]) > 0.0);
    assert!(!exposition.has("minio_system_process_locks_read_total"), "a single node has no lock server");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_internode_group_is_silent_on_a_single_node_and_reports_the_traffic_of_a_distributed_one() {
    let server = node("metrics-v3-internode").await;
    server.app.tele.conn_stats.inc_internode_input_bytes(500);
    server.app.tele.conn_stats.inc_internode_output_bytes(700);
    assert!(scrape(&server, "/system/network/internode").series.is_empty());
    server.app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    let exposition = scrape(&server, "/system/network/internode");
    assert_eq!(exposition.value("minio_system_network_internode_recv_bytes_total", &[]), 500.0);
    assert_eq!(exposition.value("minio_system_network_internode_sent_bytes_total", &[]), 700.0);
    server.app.cells.rt.is_dist_erasure.store(false, Ordering::SeqCst);
}
