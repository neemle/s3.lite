//! The realtime metrics a node collects about itself for the admin API: the drives, the host, the services and their
//! JSON form.
use crate::support::{NODE_NAME, node};
use s3lite_iam::{AuthPorts, IamStoreSlots};
use s3lite_metrics::metrics;
use s3lite_metrics::metrics_realtime::{collect_local_metrics, collect_remote_metrics};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_service_core::cmd::{CollectMetricsOpts, ObjectIO, get_local_server_property};
use s3lite_service_core::cmd::batch_types::RealtimeMetrics;
use s3lite_sysio::disk;
use s3lite_testkit::services_server::TestServer;
use s3lite_types::cmd::endpoint;
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::logger::target::loggertypes as types;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types;
use std::collections::HashSet;

async fn collect(server: &TestServer, types: admin_types::MetricType, options: &CollectMetricsOpts) -> RealtimeMetrics {
    collect_local_metrics(server.app, types, options).await
}

async fn own_endpoint(server: &TestServer) -> String {
    let app = server.app;
    let endpoints = app.cells.rt.endpoints.read().clone();
    let name = app.cells.rt.local_node_name.read().clone();
    get_local_server_property(app, endpoints, Some(&name), false).await.endpoint
}

#[tokio::test(flavor = "multi_thread")]
async fn no_type_collects_nothing() {
    let server = node("metrics-rt-none").await;
    let realtime = collect(&server, admin_types::METRICS_NONE, &CollectMetricsOpts::default()).await;
    assert!(realtime.realtime_metrics.hosts.is_empty() && realtime.by_host.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_disk_metrics_have_an_entry_per_drive_and_an_aggregate() {
    let server = node("metrics-rt-disk").await;
    server.make_bucket("alpha").await;
    server.put_object("alpha", "one", b"hello").await;
    let realtime = collect(&server, admin_types::METRICS_DISK, &CollectMetricsOpts::default()).await;
    assert_eq!(realtime.realtime_metrics.by_disk.len(), 4);
    assert!(realtime.realtime_metrics.by_disk.values().all(|disk| disk.n_disks == 1 && disk.offline == 0 && !disk.life_time_ops.is_empty()));
    let legacy = realtime.legacy();
    let aggregate = legacy.aggregated.disk.as_ref().expect("the aggregate of the drives");
    assert_eq!((aggregate.n_disks, aggregate.offline), (4, 0));
    assert_eq!(realtime.by_host.len(), 1);
    assert_eq!(realtime.realtime_metrics.hosts.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_disk_metrics_can_be_limited_to_some_drives() {
    let server = node("metrics-rt-disk-filter").await;
    let all = collect(&server, admin_types::METRICS_DISK, &CollectMetricsOpts::default()).await;
    let wanted: HashSet<String> = all.realtime_metrics.by_disk.keys().take(1).cloned().collect();
    let some = collect(&server, admin_types::METRICS_DISK, &CollectMetricsOpts { disks: wanted.clone(), ..Default::default() }).await;
    assert_eq!(some.realtime_metrics.by_disk.keys().cloned().collect::<HashSet<_>>(), wanted);
    assert_eq!(some.legacy().aggregated.disk.as_ref().unwrap().n_disks, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_that_is_not_among_the_hosts_asked_for_reports_nothing_and_one_that_is_reports() {
    let server = node("metrics-rt-hosts").await;
    let elsewhere = CollectMetricsOpts { hosts: HashSet::from(["other.example.com:9000".to_string()]), ..Default::default() };
    assert!(collect(&server, admin_types::METRICS_DISK, &elsewhere).await.by_host.is_empty());
    let endpoint = own_endpoint(&server).await;
    let here = CollectMetricsOpts { hosts: HashSet::from([endpoint.clone()]), ..Default::default() };
    let realtime = collect(&server, admin_types::METRICS_DISK, &here).await;
    assert_eq!(realtime.realtime_metrics.hosts.len(), 1);
    assert!(realtime.by_host.contains_key(&realtime.realtime_metrics.hosts[0]));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_host_metrics_are_the_cpu_the_memory_and_the_interface() {
    let server = node("metrics-rt-host").await;
    *server.app.infra.internode_interface.write() = "lo".to_string();
    let types = admin_types::METRIC_NET | admin_types::METRICS_MEM | admin_types::METRICS_CPU;
    let realtime = collect(&server, types, &CollectMetricsOpts::default()).await;
    let metrics = realtime.legacy().aggregated;
    assert_eq!(metrics.net.as_ref().unwrap().interface_name, "lo");
    assert_eq!(metrics.net.as_ref().unwrap().net_stats.name, "lo");
    let memory = metrics.mem.as_ref().unwrap();
    assert!(memory.info.total > 0 && memory.info.used <= memory.info.total);
    let cpu = metrics.cpu.as_ref().unwrap();
    assert!(cpu.cpu_count > 0 && cpu.load_stat.is_some() && cpu.times_stat.is_some());
    assert!(realtime.realtime_metrics.errors.is_empty(), "{:?}", realtime.realtime_metrics.errors);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_interface_that_does_not_exist_is_an_error_of_the_report_not_of_the_call() {
    let server = node("metrics-rt-nic").await;
    *server.app.infra.internode_interface.write() = "no-such-interface0".to_string();
    let realtime = collect(&server, admin_types::METRIC_NET, &CollectMetricsOpts::default()).await;
    assert_eq!(realtime.realtime_metrics.errors.len(), 1);
    assert!(realtime.realtime_metrics.errors[0].ends_with("(nicstats)"), "{:?}", realtime.realtime_metrics.errors);
    assert!(realtime.legacy().aggregated.net.as_ref().unwrap().net_stats.name.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_rpc_metrics_need_the_grid() {
    let server = node("metrics-rt-rpc").await;
    let realtime = collect(&server, admin_types::METRICS_RPC, &CollectMetricsOpts::default()).await;
    assert!(realtime.legacy().aggregated.rpc.is_none());
    assert!(realtime.realtime_metrics.errors.iter().any(|error| error.ends_with("Grid not initialized")), "{:?}", realtime.realtime_metrics.errors);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_state_metrics_are_the_scanner_the_os_the_batch_jobs_and_the_site_resync() {
    let server = node("metrics-rt-state").await;
    let types = admin_types::METRICS_SCANNER | admin_types::METRICS_OS | admin_types::METRICS_BATCH_JOBS | admin_types::METRICS_SITE_RESYNC;
    let realtime = collect(&server, types, &CollectMetricsOpts { job_id: "no-such-job".to_string(), dep_id: "dep-1".to_string(), ..Default::default() }).await;
    let legacy = realtime.legacy().aggregated;
    assert!(legacy.scanner.is_some() && legacy.os.is_some());
    assert!(legacy.batch_jobs.as_ref().unwrap().jobs.is_empty(), "no batch job ran");
    assert!(legacy.site_resync.is_none(), "site replication is not enabled");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_report_has_a_json_form_that_reads_back_and_a_legacy_form_for_the_admin_client() {
    let server = node("metrics-rt-json").await;
    let realtime = collect(&server, admin_types::METRICS_DISK | admin_types::METRICS_BATCH_JOBS, &CollectMetricsOpts::default()).await;
    let json = serde_json::to_vec(&realtime).expect("the report encodes");
    let back: RealtimeMetrics = serde_json::from_slice(&json).expect("the report decodes");
    assert_eq!(back.realtime_metrics.by_disk.len(), 4);
    assert_eq!(back.realtime_metrics.hosts, realtime.realtime_metrics.hosts);
    assert_eq!(back.by_host.len(), 1);
    let legacy = realtime.legacy();
    assert_eq!(legacy.by_disk.len(), 4);
    assert!(legacy.aggregated.batch_jobs.is_some() && legacy.aggregated.disk.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_single_node_has_no_remote_metrics_and_merging_reports_adds_the_hosts() {
    let server = node("metrics-rt-remote").await;
    let remote = collect_remote_metrics(&server.app.notify, server.app.host_ports(), &Ctx::background(), admin_types::METRICS_DISK, &CollectMetricsOpts::default()).await;
    assert!(remote.by_host.is_empty() && remote.realtime_metrics.by_disk.is_empty());
    let mut all = collect(&server, admin_types::METRICS_DISK, &CollectMetricsOpts::default()).await;
    let mut other = RealtimeMetrics::default();
    other.by_host.insert("node-2".to_string(), Default::default());
    all.merge(Some(&other));
    assert_eq!(all.by_host.len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_listens_on_all_interfaces_reports_under_the_name_of_its_node() {
    let server = node("metrics-rt-wildcard").await;
    *server.app.cells.rt.srv_addr.write() = ":9000".to_string();
    let realtime = collect(&server, admin_types::METRICS_DISK, &CollectMetricsOpts::default()).await;
    assert_eq!(realtime.realtime_metrics.hosts, [NODE_NAME]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_distributed_node_without_peers_has_no_remote_metrics() {
    let server = node("metrics-rt-dist").await;
    server.app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    let remote = collect_remote_metrics(&server.app.notify, server.app.host_ports(), &Ctx::background(), admin_types::METRICS_DISK, &CollectMetricsOpts::default()).await;
    server.app.cells.rt.is_dist_erasure.store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(remote.by_host.is_empty());
}
