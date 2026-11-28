//! The pieces of the realtime metrics that do not need a running node: which host a report is for, what a drive reports
//! and how a host that cannot tell its CPU times is recorded.

use super::*;

#[tokio::test]
async fn local_realtime_reports_cpu_memory_and_the_configured_interface() {
    let app = app();
    *app.cells.rt.local_node_name.write() = "metrics-node:9000".into();
    *app.infra.internode_interface.write() = "lo".into();
    let types = admin_types::METRIC_NET | admin_types::METRICS_MEM | admin_types::METRICS_CPU;
    let report = collect_local_metrics(app, types, &CollectMetricsOpts::default()).await;
    let metrics = report.aggregated.metrics;
    let net = metrics.net.unwrap();
    assert_eq!(net.interface_name, "lo");
    assert_eq!(net.net_stats.name, "lo");
    assert!(metrics.mem.unwrap().info.total > 0);
    let cpu = metrics.cpu.unwrap();
    assert!(cpu.cpu_count > 0);
    assert!(cpu.times_stat.is_some());
    assert!(report.realtime_metrics.errors.is_empty());
}

#[tokio::test]
async fn local_realtime_reports_an_interface_that_no_longer_exists() {
    let app = app();
    *app.infra.internode_interface.write() = "removed-nic".into();
    let report = collect_local_metrics(app, admin_types::METRIC_NET, &CollectMetricsOpts::default()).await;
    let net = report.aggregated.metrics.net.unwrap();
    assert_eq!(net.interface_name, "removed-nic");
    assert!(net.net_stats.name.is_empty());
    assert_eq!(report.realtime_metrics.errors.len(), 1);
    assert!(report.realtime_metrics.errors[0].contains("removed-nic interface not found"));
}

#[tokio::test]
async fn local_realtime_explains_why_rpc_metrics_are_missing_before_grid_startup() {
    let app = app();
    *app.cells.rt.srv_addr.write() = "metrics-node:9000".into();
    let report = collect_local_metrics(app, admin_types::METRICS_RPC, &CollectMetricsOpts::default()).await;
    assert!(report.aggregated.metrics.rpc.is_none());
    assert_eq!(report.realtime_metrics.errors, ["metrics-node:9000: Grid not initialized"]);
}

#[tokio::test]
async fn local_realtime_reads_connection_counts_from_the_initialized_grid() {
    use s3lite_grid::internal::grid::{ManagerOptions, new_manager};
    use std::sync::Arc;

    let app = app();
    let node = "http://metrics-node:9000".to_owned();
    let grid = new_manager(Ctx::background(), ManagerOptions {
        local: node.clone(),
        hosts: vec![node],
        auth_fn: Some(Arc::new(|| panic!("the grid has no peers to authenticate"))),
        auth_token: Some(Arc::new(|_| panic!("the grid has no peers to authenticate"))),
        dialer: Some(Arc::new(|_, _| panic!("the grid has no peers to dial"))),
        ..Default::default()
    }).unwrap();
    app.infra.grid.store(Some(grid));
    let report = collect_local_metrics(app, admin_types::METRICS_RPC, &CollectMetricsOpts::default()).await;
    assert_eq!(report.aggregated.metrics.rpc.unwrap().connected, 0);
    assert!(report.realtime_metrics.errors.is_empty());
}
use crate::cmd::{
    AppState, CollectMetricsOpts, RealtimeMetricGroups, RealtimeMetrics,
    collect_local_disks_metrics,
};
use std::collections::{HashMap, HashSet};
use s3lite_admin_types as admin_types;
use anyhow::anyhow;
fn app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

fn collector<'a>(app: &'a AppState, options: &'a CollectMetricsOpts) -> LocalCollector<'a> {
    LocalCollector { app, options, host_name: "node-1:9000".to_string(), report: RealtimeMetrics::default() }
}

#[tokio::test]
async fn the_report_is_named_by_the_address_the_server_listens_on() {
    let app = app();
    *app.cells.rt.srv_addr.write() = "10.0.0.5:9000".to_string();
    assert_eq!(reporting_host_name(app, &CollectMetricsOpts::default()).await.as_deref(), Some("10.0.0.5:9000"));
}

#[tokio::test]
async fn a_server_that_listens_on_all_interfaces_reports_under_the_name_of_its_node() {
    let app = app();
    *app.cells.rt.srv_addr.write() = ":9000".to_string();
    *app.cells.rt.local_node_name.write() = "node-1:9000".to_string();
    assert_eq!(reporting_host_name(app, &CollectMetricsOpts::default()).await.as_deref(), Some("node-1:9000"));
    *app.cells.rt.local_node_name.write() = ":9000".to_string();
    assert_eq!(reporting_host_name(app, &CollectMetricsOpts::default()).await.as_deref(), Some(":9000"), "a node that has no name keeps the address");
}

#[tokio::test]
async fn a_node_that_is_not_among_the_hosts_asked_for_has_no_name_to_report_under() {
    let options = CollectMetricsOpts { hosts: HashSet::from(["other:9000".to_string()]), ..Default::default() };
    assert_eq!(reporting_host_name(app(), &options).await, None);
}

#[test]
fn a_host_that_cannot_tell_its_cpu_times_is_an_error_of_the_report() {
    let app = app();
    let options = CollectMetricsOpts::default();
    let mut failing = collector(app, &options);
    failing.record_cpu(Err(anyhow!("/proc/stat is gone")));
    assert_eq!(failing.report.realtime_metrics.errors, ["node-1:9000: /proc/stat is gone (cpuTimes)"]);
    assert!(failing.report.aggregated.metrics.cpu.as_ref().unwrap().times_stat.is_none());
    let mut working = collector(app, &options);
    working.record_cpu(Ok(admin_types::TimesStat { user: 1.0, ..Default::default() }));
    assert!(working.report.realtime_metrics.errors.is_empty());
    assert_eq!(working.report.aggregated.metrics.cpu.as_ref().unwrap().times_stat.as_ref().unwrap().user, 1.0);
}

fn drive(state: &str) -> admin_types::Disk {
    let counters = admin_types::DiskMetrics {
        api_calls: HashMap::from([("ReadFile".to_string(), 12), ("DeleteFile".to_string(), 0)]),
        last_minute: HashMap::from([
            ("ReadFile".to_string(), admin_types::TimedAction { count: 3, acc_time: 900, ..Default::default() }),
            ("DeleteFile".to_string(), admin_types::TimedAction::default()),
        ]),
        ..Default::default()
    };
    admin_types::Disk { endpoint: "/mnt/d1".to_string(), state: state.to_string(), healing: true, metrics: Some(counters), major: u32::MAX, minor: u32::MAX, ..Default::default() }
}

#[test]
fn an_online_drive_reports_the_operations_it_served_and_that_it_heals() {
    let metric = online_drive_metric(&drive(admin_types::DRIVE_STATE_OK), None);
    assert_eq!((metric.n_disks, metric.healing, metric.offline), (1, 1, 0));
    assert_eq!(metric.life_time_ops, HashMap::from([("ReadFile".to_string(), 12)]), "an operation that never ran is left out");
    assert_eq!(metric.last_minute.operations.keys().collect::<Vec<_>>(), ["ReadFile"]);
    assert_eq!(metric.last_minute.operations["ReadFile"].count, 3);
    assert_eq!(metric.io_stats.read_i_os, 0, "no kernel counters for a device that does not exist");
    assert!(drive_io_stats(&drive(admin_types::DRIVE_STATE_OK)).is_none());
}

#[test]
fn a_drive_without_counters_reports_just_that_it_is_there() {
    let bare = admin_types::Disk { endpoint: "/mnt/d2".to_string(), major: u32::MAX, minor: u32::MAX, ..Default::default() };
    let metric = online_drive_metric(&bare, None);
    assert_eq!((metric.n_disks, metric.healing), (1, 0));
    assert!(metric.life_time_ops.is_empty() && metric.last_minute.operations.is_empty());
}

#[tokio::test]
async fn without_an_object_layer_there_are_no_drive_metrics() {
    assert!(collect_local_disks_metrics(&app().infra, &HashSet::new()).await.is_empty());
}

#[test]
fn the_kernel_counters_of_a_device_are_reported_as_they_are() {
    let counters = disk::IOStats { read_i_os: 1, read_merges: 2, read_sectors: 3, read_ticks: 4, write_i_os: 5, write_merges: 6, write_sectors: 7, write_ticks: 8, current_i_os: 9, total_ticks: 10, req_ticks: 11, discard_i_os: 12, discard_merges: 13, discard_sectors: 14, discard_ticks: 15, flush_i_os: 16, flush_ticks: 17 };
    let stats = io_stats_of(&counters);
    assert_eq!((stats.read_i_os, stats.read_merges, stats.read_sectors, stats.read_ticks), (1, 2, 3, 4));
    assert_eq!((stats.write_i_os, stats.write_merges, stats.write_sectors, stats.write_ticks), (5, 6, 7, 8));
    assert_eq!((stats.current_i_os, stats.total_ticks, stats.req_ticks), (9, 10, 11));
    assert_eq!((stats.discard_i_os, stats.discard_merges, stats.discard_sectors, stats.discard_ticks, stats.flush_i_os, stats.flush_ticks), (12, 13, 14, 15, 16, 17));
}

#[test]
fn a_drive_with_kernel_counters_reports_them() {
    let counters = admin_types::DiskIOStats { read_i_os: 42, ..Default::default() };
    let metric = online_drive_metric(&drive(admin_types::DRIVE_STATE_OK), Some(counters));
    assert_eq!(metric.io_stats.read_i_os, 42);
}

#[test]
fn a_host_without_grid_has_no_rpc_metrics_and_an_error_and_one_with_a_grid_has_its_statistics() {
    let app = app();
    let options = CollectMetricsOpts::default();
    let mut without = collector(app, &options);
    without.record_rpc(None);
    assert_eq!(without.report.realtime_metrics.errors, ["node-1:9000: Grid not initialized"]);
    assert!(without.report.aggregated.metrics.rpc.is_none());
    let mut with = collector(app, &options);
    with.record_rpc(Some(admin_types::RPCMetrics { connected: 3, ..Default::default() }));
    assert!(with.report.realtime_metrics.errors.is_empty());
    assert_eq!(with.report.aggregated.metrics.rpc.as_ref().unwrap().connected, 3);
}

#[test]
fn the_reports_of_the_peers_are_merged_into_one() {
    let mut first = RealtimeMetrics::default();
    first.realtime_metrics.hosts.push("node-2:9000".to_string());
    first.by_host.insert("node-2:9000".to_string(), RealtimeMetricGroups::default());
    let mut second = RealtimeMetrics::default();
    second.realtime_metrics.hosts.push("node-3:9000".to_string());
    second.by_host.insert("node-3:9000".to_string(), RealtimeMetricGroups::default());
    let merged = merge_reports(&[first, second]);
    assert_eq!(merged.realtime_metrics.hosts, ["node-2:9000", "node-3:9000"]);
    assert_eq!(merged.by_host.len(), 2);
    assert!(merge_reports(&[]).by_host.is_empty());
}

#[tokio::test]
async fn a_local_request_for_no_metric_groups_leaves_the_report_empty() {
    let app = app();
    *app.cells.rt.srv_addr.write() = "local.example:9000".to_owned();

    let report = collect_local_metrics(app, admin_types::METRICS_NONE, &CollectMetricsOpts::default()).await;

    assert!(report.realtime_metrics.hosts.is_empty());
    assert!(report.realtime_metrics.errors.is_empty());
    assert!(report.by_host.is_empty());
}

#[tokio::test]
async fn local_resync_reporting_selects_the_deployment_and_only_requested_groups() {
    use crate::cmd::{RESYNC_FAILED, RESYNC_STARTED, ResyncState, SiteResyncMetrics, SiteResyncStatus};

    let app = app();
    let host = "local.example:9000";
    *app.cells.rt.srv_addr.write() = host.to_owned();
    let updated_at = Timestamp::from_unix(1_700_000_000, 0).unwrap();
    let resync = SiteResyncMetrics {
        repl: &app.repl,
        infra: &app.infra,
        rw_mutex: Default::default(),
    };
    let mut status = SiteResyncStatus {
        depl_id: "destination".to_owned(),
        status: RESYNC_STARTED,
        tot_buckets: 2,
        bucket_statuses: [
            ("photos".to_owned(), RESYNC_FAILED),
            ("logs".to_owned(), RESYNC_STARTED),
        ]
        .into(),
        ..Default::default()
    };
    status.last_update = updated_at;
    status.replicated_count = 7;
    status.replicated_size = 512;
    {
        let mut state = resync.rw_mutex.write();
        state.peer_resync_map.insert(
            "destination".to_owned(),
            ResyncState {
                resync_id: "resync-1".to_owned(),
                ..Default::default()
            },
        );
        state.resync_status.insert("resync-1".to_owned(), status);
    }
    *app.repl.site_resync_metrics.write() = Some(std::sync::Arc::new(resync));

    let options = CollectMetricsOpts {
        dep_id: "destination".to_owned(),
        ..Default::default()
    };
    let report = collect_local_metrics(app, admin_types::METRICS_SITE_RESYNC, &options).await;
    assert_eq!(report.realtime_metrics.hosts, [host]);
    assert!(report.realtime_metrics.errors.is_empty());
    assert_eq!(report.by_host.len(), 1);
    let stats = report.aggregated.metrics.site_resync.as_ref().unwrap();
    assert_eq!(report.by_host[host].metrics.site_resync.as_ref(), Some(stats));
    assert_eq!(stats.resync_id, "resync-1");
    assert_eq!(stats.collected_at, updated_at);
    assert_eq!(stats.replicated_count, 7);
    assert_eq!(stats.replicated_size, 512);
    assert_eq!(stats.num_buckets, 2);
    assert_eq!(stats.failed_buckets, ["photos"]);
    assert!(report.aggregated.metrics.disk.is_none());
    assert!(report.aggregated.metrics.rpc.is_none());

    let options = CollectMetricsOpts {
        dep_id: "unrelated".to_owned(),
        ..Default::default()
    };
    let report = collect_local_metrics(
        app,
        admin_types::METRICS_SITE_RESYNC | admin_types::METRICS_RPC,
        &options,
    )
    .await;
    assert_eq!(report.realtime_metrics.hosts, [host]);
    assert!(report.by_host[host].metrics.site_resync.is_none());
    assert_eq!(
        report.realtime_metrics.errors,
        ["local.example:9000: Grid not initialized"]
    );
    assert!(report.aggregated.metrics.rpc.is_none());
}

#[tokio::test]
async fn a_standalone_node_does_not_include_itself_in_remote_metrics() {
    let app = app();
    *app.cells.rt.srv_addr.write() = "local.example:9000".to_owned();

    let report = collect_remote_metrics(
        &app.notify,
        app.host_ports(),
        &Ctx::background(),
        admin_types::METRICS_RPC,
        &CollectMetricsOpts::default(),
    )
    .await;

    assert!(report.realtime_metrics.hosts.is_empty());
    assert!(report.realtime_metrics.errors.is_empty());
    assert!(report.by_host.is_empty());
    assert!(report.aggregated.metrics.rpc.is_none());
}

#[tokio::test]
async fn the_local_report_includes_only_the_requested_state_and_drive_groups() {
    let app = app();
    let host = "local.example:9000";
    *app.cells.rt.srv_addr.write() = host.into();
    let requested = admin_types::METRICS_SCANNER | admin_types::METRICS_OS | admin_types::METRICS_DISK;
    let report = collect_local_metrics(app, requested, &CollectMetricsOpts::default()).await;

    assert_eq!(report.realtime_metrics.hosts, [host]);
    let groups = &report.by_host[host];
    assert!(groups.metrics.scanner.is_some());
    assert!(groups.metrics.os.is_some());
    assert_eq!(groups.metrics.disk.as_ref().unwrap().n_disks, 0);
    assert!(groups.metrics.cpu.is_none());
    assert!(groups.batch_jobs.is_none());
    assert!(report.realtime_metrics.by_disk.is_empty());
}

#[tokio::test]
async fn a_host_filter_can_exclude_the_node_before_collecting_any_metrics() {
    let app = app();
    let requested = admin_types::METRICS_SCANNER | admin_types::METRICS_OS;
    let options = CollectMetricsOpts { hosts: HashSet::from(["another-node:9000".into()]), ..Default::default() };
    let report = collect_local_metrics(app, requested, &options).await;
    assert!(report.by_host.is_empty());
    assert!(report.realtime_metrics.hosts.is_empty());
    assert!(report.aggregated.metrics.scanner.is_none());
    assert!(report.aggregated.metrics.os.is_none());
}

#[tokio::test]
async fn a_distributed_node_returns_an_empty_remote_report_when_no_peers_respond() {
    let app = app();
    app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    app.notify.notification_sys.svc_set(Some(std::sync::Arc::new(crate::NoPeers)));
    let report = collect_remote_metrics(
        &app.notify,
        app.host_ports(),
        &Ctx::background(),
        admin_types::METRICS_RPC,
        &CollectMetricsOpts::default(),
    )
    .await;
    assert!(report.by_host.is_empty());
    assert!(report.realtime_metrics.hosts.is_empty());
}

#[test]
fn a_drive_projects_nonzero_lifetime_and_recent_operations_independently() {
    let drive = admin_types::Disk {
        metrics: Some(admin_types::DiskMetrics {
            api_calls: [("Read".to_owned(), 11), ("List".to_owned(), 0)].into(),
            last_minute: [
                (
                    "Read".to_owned(),
                    admin_types::TimedAction {
                        bytes: 512,
                        ..Default::default()
                    },
                ),
                (
                    "List".to_owned(),
                    admin_types::TimedAction {
                        count: 2,
                        acc_time: 80,
                        min_time: 30,
                        max_time: 50,
                        bytes: 160,
                    },
                ),
            ]
            .into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let counters = admin_types::DiskIOStats {
        read_i_os: 13,
        flush_ticks: 9,
        ..Default::default()
    };

    let metric = online_drive_metric(&drive, Some(counters.clone()));

    assert_eq!((metric.n_disks, metric.healing, metric.offline), (1, 0, 0));
    assert_eq!(metric.life_time_ops, HashMap::from([("Read".to_owned(), 11)]));
    assert_eq!(metric.last_minute.operations.len(), 1);
    let list = &metric.last_minute.operations["List"];
    assert_eq!(
        (list.count, list.acc_time, list.min_time, list.max_time, list.bytes),
        (2, 80, 30, 50, 160)
    );
    assert_eq!(metric.io_stats, counters);
}

#[test]
fn peer_report_merge_aggregates_shared_counters_and_preserves_host_details() {
    let report = |host: &str, count, disk_reads, error: &str, final_| {
        let mut report = RealtimeMetrics::default();
        report.realtime_metrics.hosts.push(host.to_owned());
        report.realtime_metrics.errors.push(error.to_owned());
        report.realtime_metrics.final_ = final_;
        report.realtime_metrics.by_disk.insert(
            "shared".to_owned(),
            admin_types::DiskMetric {
                n_disks: 1,
                life_time_ops: [("Read".to_owned(), disk_reads)].into(),
                ..Default::default()
            },
        );
        report.aggregated.metrics.rpc = Some(admin_types::RPCMetrics {
            connected: count,
            ..Default::default()
        });
        report.by_host.insert(host.to_owned(), report.aggregated.clone());
        report
    };
    let reports = [
        report("first", 2, 3, "first detail", false),
        report("second", 5, 7, "second detail", true),
    ];

    let result = merge_reports(&reports);

    assert_eq!(result.realtime_metrics.hosts, ["first", "second"]);
    assert_eq!(result.realtime_metrics.errors, ["first detail", "second detail"]);
    assert!(result.realtime_metrics.final_);
    assert_eq!(result.aggregated.metrics.rpc.as_ref().unwrap().connected, 7);
    assert_eq!(result.by_host["first"].metrics.rpc.as_ref().unwrap().connected, 2);
    assert_eq!(result.by_host["second"].metrics.rpc.as_ref().unwrap().connected, 5);
    let disk = &result.realtime_metrics.by_disk["shared"];
    assert_eq!(disk.n_disks, 2);
    assert_eq!(disk.life_time_ops["Read"], 10);
}
