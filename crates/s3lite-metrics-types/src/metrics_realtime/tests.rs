//! The pieces of the realtime metrics that do not need a running node: which host a report is for, what a drive reports
//! and how a host that cannot tell its CPU times is recorded.

use s3lite_service_core::cmd::AppState;
use s3lite_service_core::cmd::CollectMetricsOpts;
use std::collections::HashMap;
use std::collections::HashSet;
use s3lite_service_core::cmd::RealtimeMetricGroups;
use s3lite_service_core::cmd::RealtimeMetrics;
use s3lite_admin_types as admin_types;
use anyhow::anyhow;
use crate::collect_local_disks_metrics;
fn app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

fn collector<'a>(app: &'a AppState, options: &'a CollectMetricsOpts) -> LocalCollector<'a> {
    LocalCollector { app, options, host_name: "node-1:9000".to_string(), report: RealtimeMetrics::default() }
}

#[tokio::test]
async fn the_report_is_named_by_the_address_the_server_listens_on() {
    let app = app();
    *app.rt.srv_addr.write() = "10.0.0.5:9000".to_string();
    assert_eq!(reporting_host_name(app, &CollectMetricsOpts::default()).await.as_deref(), Some("10.0.0.5:9000"));
}

#[tokio::test]
async fn a_server_that_listens_on_all_interfaces_reports_under_the_name_of_its_node() {
    let app = app();
    *app.rt.srv_addr.write() = ":9000".to_string();
    *app.rt.local_node_name.write() = "node-1:9000".to_string();
    assert_eq!(reporting_host_name(app, &CollectMetricsOpts::default()).await.as_deref(), Some("node-1:9000"));
    *app.rt.local_node_name.write() = ":9000".to_string();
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
    assert!(collect_local_disks_metrics(app(), &HashSet::new()).await.is_empty());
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
