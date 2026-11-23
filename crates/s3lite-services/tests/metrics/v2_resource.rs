//! The v2 resource endpoint: the resource metrics the collection loop of a node records about its drives, interface,
//! memory and CPU.
use crate::support::{V3Scrape, drives_of, node, node_scrape, resource_scrape};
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
use s3lite_metrics::metrics_resource::{collect_resource_metrics_every, init_metrics_resource};
use s3lite_ctx::Ctx;
use std::time::Duration;

/// A node whose collection loop (a cycle every 200ms) has run its first cycle.
async fn collecting_node(tag: &str) -> (TestServer, Ctx, tokio::task::JoinHandle<()>) {
    let server = node(tag).await;
    *server.app.infra.internode_interface.write() = "lo".to_string();
    init_metrics_resource(server.app);
    let app = server.app;
    let ctx = Ctx::background().child();
    let collection = tokio::spawn({
        let ctx = ctx.clone();
        async move { collect_resource_metrics_every(app, &ctx, Duration::from_millis(200)).await }
    });
    for _ in 0..100 {
        init_metrics_resource(app);
        if resource_scrape(&server).await.has("minio_node_drive_total_bytes") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    (server, ctx, collection)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_resource_endpoint_reports_the_drives_of_the_node() {
    let (server, ctx, collection) = collecting_node("metrics-resource-drives").await;
    let exposition = resource_scrape(&server).await;
    ctx.cancel();
    collection.await.expect("the loop ends when its context does");
    let drives = drives_of(&exposition, "minio_node_drive_total_bytes", "drive");
    assert_eq!(drives.len(), 4);
    assert_eq!(drives_of(&exposition, "minio_node_drive_used_bytes", "drive"), drives);
    assert_eq!(drives_of(&exposition, "minio_node_drive_total_inodes", "drive"), drives);
    assert_eq!(drives_of(&exposition, "minio_node_drive_used_inodes", "drive"), drives);
    assert!(exposition.series.iter().filter(|series| series.name == "minio_node_drive_total_bytes").all(|series| series.value > 0.0));
    assert!(!exposition.has("minio_node_drive_total_bytes_avg"), "a drive has no average and no maximum");
    assert_eq!(exposition.help("minio_node_drive_total_bytes"), Some("Total bytes on a drive"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_resource_endpoint_reports_the_memory_cpu_and_interface_with_their_average_and_maximum() {
    let (server, ctx, collection) = collecting_node("metrics-resource-host").await;
    let exposition = resource_scrape(&server).await;
    ctx.cancel();
    collection.await.expect("the loop ends when its context does");
    let total = exposition.value("minio_node_mem_total", &[]);
    assert!(total > 0.0);
    assert_eq!(exposition.value("minio_node_mem_total_avg", &[]), total);
    assert_eq!(exposition.value("minio_node_mem_total_max", &[]), total);
    assert!(exposition.value("minio_node_mem_used_perc", &[]) > 0.0);
    assert!(exposition.has("minio_node_cpu_avg_idle") && exposition.has("minio_node_cpu_avg_idle_avg") && exposition.has("minio_node_cpu_avg_idle_max"));
    assert!(exposition.has("minio_node_cpu_avg_load1") && exposition.has("minio_node_cpu_avg_load1_perc"));
    assert_eq!(exposition.help("minio_node_cpu_avg_idle"), Some("CPU idle time"));
    assert!(exposition.find("minio_node_if_rx_bytes", &[("interface", "lo")]).is_some(), "the loopback interface was named as the internode interface");
    assert!(exposition.find("minio_node_if_tx_bytes_max", &[("interface", "lo")]).is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_resource_endpoint_is_empty_until_the_first_cycle_has_run() {
    let server = node("metrics-resource-empty").await;
    let exposition = resource_scrape(&server).await;
    assert!(exposition.series.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cpu_metrics_of_the_v3_group_use_the_averages_of_the_collection_loop() {
    let (server, ctx, collection) = collecting_node("metrics-resource-v3cpu").await;
    let exposition = V3Scrape::of(&server).scrape("/system/cpu", &[]).expect("the cpu group");
    ctx.cancel();
    collection.await.expect("the loop ends when its context does");
    assert!(exposition.has("minio_system_cpu_avg_idle") && exposition.has("minio_system_cpu_avg_iowait"), "{}", exposition.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_second_cycle_of_the_loop_adds_the_io_of_the_drives_per_second() {
    let (server, ctx, collection) = collecting_node("metrics-resource-cycles").await;
    let mut exposition = resource_scrape(&server).await;
    for _ in 0..50 {
        if exposition.has("minio_node_drive_reads_per_sec") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        init_metrics_resource(server.app);
        exposition = resource_scrape(&server).await;
    }
    let first_cycle = *server.app.tele.last_drive_stats_refresh.read();
    for _ in 0..50 {
        if *server.app.tele.last_drive_stats_refresh.read() > first_cycle {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(*server.app.tele.last_drive_stats_refresh.read() > first_cycle, "a second cycle ran");
    ctx.cancel();
    collection.await.expect("the loop ends when its context does");
    for name in ["minio_node_drive_reads_per_sec", "minio_node_drive_writes_per_sec", "minio_node_drive_reads_kb_per_sec", "minio_node_drive_writes_kb_per_sec", "minio_node_drive_reads_await", "minio_node_drive_writes_await", "minio_node_drive_perc_util"] {
        assert_eq!(drives_of(&exposition, name, "drive").len(), 4, "{name}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_drive_that_is_gone_is_left_out_of_the_drive_resources() {
    let server = node("metrics-resource-lost").await;
    let drives = drives_of(&node_scrape(&server).await, "minio_node_drive_total_bytes", "drive");
    std::fs::remove_dir_all(&drives[0]).expect("the drive directory is removed");
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let ctx = Ctx::background().child();
    let app = server.app;
    let task = tokio::spawn({
        let ctx = ctx.clone();
        async move { collect_resource_metrics_every(app, &ctx, Duration::from_secs(60)).await }
    });
    let mut exposition = resource_scrape(&server).await;
    for _ in 0..50 {
        init_metrics_resource(app);
        exposition = resource_scrape(&server).await;
        if exposition.has("minio_node_drive_total_bytes") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    ctx.cancel();
    task.await.expect("the loop ends");
    let reported = drives_of(&exposition, "minio_node_drive_total_bytes", "drive");
    assert!(!reported.contains(&drives[0]) && reported.len() == 3, "{reported:?}");
}
