//! Drives that fail under a running node: the drive is gone from the host, and the metrics say so in every endpoint.
use crate::support::{V3Scrape, cluster, drives_of, node, node_scrape, refresh};
use s3lite_metrics::metrics_realtime::collect_local_metrics;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::{BucketMetadataRegistry, CollectMetricsOpts, ObjectIO};
use s3lite_sysio::disk;
use s3lite_testkit::services_server::TestServer;
use s3lite_types::cmd::endpoint;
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
use s3lite_services::admin_types;

/// The drives of the node, as the metrics name them.
async fn drive_paths(server: &TestServer) -> Vec<String> {
    drives_of(&node_scrape(server).await, "minio_node_drive_total_bytes", "drive")
}

/// The drives are lost: their directories vanish while the node runs.
fn lose(paths: &[String]) {
    for path in paths {
        std::fs::remove_dir_all(path).expect("the drive directory is removed");
    }
}

/// The node notices the lost drives: the drive information it keeps expires after a while.
async fn wait_until_offline(server: &TestServer, count: usize) {
    for _ in 0..100 {
        let realtime = collect_local_metrics(server.app, admin_types::METRICS_DISK, &CollectMetricsOpts::default()).await;
        if realtime.realtime_metrics.by_disk.values().filter(|disk| disk.offline == 1).count() >= count {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("the node did not notice that {count} drive(s) are gone");
}

async fn node_with_lost_drives(tag: &str, lost: usize) -> (TestServer, Vec<String>) {
    let server = node(tag).await;
    server.make_bucket("alpha").await;
    server.put_object("alpha", "one", b"hello").await;
    let drives = drive_paths(&server).await;
    lose(&drives[..lost]);
    wait_until_offline(&server, lost).await;
    refresh(&server);
    (server, drives[..lost].to_vec())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_drive_is_counted_offline_by_the_cluster_and_node_endpoints() {
    let (server, _) = node_with_lost_drives("metrics-fault-v2", 1).await;
    let cluster_scrape = cluster(&server).await;
    assert_eq!(cluster_scrape.value("minio_cluster_drive_offline_total", &[]), 1.0);
    assert_eq!(cluster_scrape.value("minio_cluster_drive_online_total", &[]), 3.0);
    assert_eq!(cluster_scrape.value("minio_cluster_drive_total", &[]), 4.0);
    assert_eq!(cluster_scrape.value("minio_cluster_health_erasure_set_online_drives", &[("pool", "0"), ("set", "0")]), 3.0);
    let node_scrape = node_scrape(&server).await;
    assert_eq!(node_scrape.value("minio_node_drive_offline_total", &[]), 1.0);
    assert_eq!(node_scrape.value("minio_node_drive_online_total", &[]), 3.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_drive_is_unhealthy_in_the_v3_drive_and_health_groups() {
    let (server, lost) = node_with_lost_drives("metrics-fault-v3", 1).await;
    let v3 = V3Scrape::of(&server);
    let drives = v3.scrape("/system/drive", &[]).expect("the drive group");
    assert_eq!(drives.value("minio_system_drive_offline_count", &[]), 1.0);
    assert_eq!(drives.value("minio_system_drive_online_count", &[]), 3.0);
    assert_eq!(drives.value("minio_system_drive_count", &[]), 4.0);
    assert_eq!(drives.find("minio_system_drive_health", &[("drive", lost[0].as_str())]).map(|series| series.value), None, "an offline drive reports 0, which is not exported");
    assert_eq!(drives.of("minio_system_drive_health").len(), 3);
    let health = v3.scrape("/cluster/health", &[]).expect("the health group");
    assert_eq!(health.value("minio_cluster_health_drives_offline_count", &[]), 1.0);
    assert_eq!(health.value("minio_cluster_health_drives_online_count", &[]), 3.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_set_that_lost_one_drive_has_no_write_tolerance_left_but_still_reads() {
    let (server, _) = node_with_lost_drives("metrics-fault-tolerance", 1).await;
    let exposition = V3Scrape::of(&server).scrape("/cluster/erasure-set", &[]).expect("the erasure set group");
    let set = [("pool_id", "0"), ("set_id", "0")];
    assert_eq!(exposition.value("minio_cluster_erasure_set_online_drives_count", &set), 3.0);
    assert_eq!(exposition.value("minio_cluster_erasure_set_read_tolerance", &set), 1.0);
    assert!(exposition.find("minio_cluster_erasure_set_write_tolerance", &set).is_none(), "a tolerance of zero is not exported");
    assert_eq!(exposition.value("minio_cluster_erasure_set_write_health", &set), 1.0);
    assert_eq!(exposition.value("minio_cluster_erasure_set_read_health", &set), 1.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_set_that_lost_two_drives_cannot_write_any_more() {
    let (server, _) = node_with_lost_drives("metrics-fault-quorum", 2).await;
    let v3 = V3Scrape::of(&server).scrape("/cluster/erasure-set", &[]).expect("the erasure set group");
    let set = [("pool_id", "0"), ("set_id", "0")];
    assert_eq!(v3.value("minio_cluster_erasure_set_online_drives_count", &set), 2.0);
    assert!(v3.find("minio_cluster_erasure_set_write_health", &set).is_none(), "the set cannot write: health 0 is not exported");
    assert!(v3.find("minio_cluster_erasure_set_write_tolerance", &set).is_none(), "a negative tolerance is not exported");
    assert!(v3.find("minio_cluster_erasure_set_health", &set).is_none(), "the set is not healthy");
    assert_eq!(v3.value("minio_cluster_erasure_set_read_health", &set), 1.0);
    let v2 = cluster(&server).await;
    assert_eq!(v2.value("minio_cluster_health_erasure_set_online_drives", &[("pool", "0"), ("set", "0")]), 2.0);
    assert_eq!(v2.value("minio_cluster_drive_offline_total", &[]), 2.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_realtime_metrics_count_a_lost_drive_as_offline() {
    let (server, lost) = node_with_lost_drives("metrics-fault-realtime", 1).await;
    let realtime = collect_local_metrics(server.app, admin_types::METRICS_DISK, &CollectMetricsOpts::default()).await;
    let offline: Vec<&String> = realtime.realtime_metrics.by_disk.iter().filter(|(_, disk)| disk.offline == 1).map(|(endpoint, _)| endpoint).collect();
    assert_eq!(offline.len(), 1, "{lost:?}");
    assert_eq!(realtime.legacy().aggregated.disk.unwrap().offline, 1);
}
