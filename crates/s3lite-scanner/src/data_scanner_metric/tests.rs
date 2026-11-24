//! The counters and latencies of the data scanner: what each kind of measurement adds, what the report of the admin API shows,
//! and the bounds of the lookups.
use s3lite_time::Timestamp;
use crate::cmd::{AppState, ScannerMetrics};
use s3lite_types::reloc::usage_cache::CurrentScannerCycle;
use std::time::Duration;
use std::collections::HashMap;
use crate::cmd::ScannerMetric::{
    ScannerMetricApplyAll, ScannerMetricCheckMissing, ScannerMetricLast,
    ScannerMetricLastRealtime, ScannerMetricReadMetadata, ScannerMetricScanCycle,
    ScannerMetricScanObject, ScannerMetricYield,
};
use s3lite_admin_types as admin_types;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use std::sync::atomic::Ordering;

#[test]
fn every_measurement_adds_to_the_count_of_its_metric_and_the_realtime_ones_to_the_latency() {
    let app = AppState::new();
    let metrics = ScannerMetrics::default();

    metrics.time(ScannerMetricYield)();
    metrics.time_n(ScannerMetricCheckMissing)(3);
    metrics.time_size(ScannerMetricReadMetadata)(512);
    metrics.inc_time(ScannerMetricApplyAll, Duration::from_millis(5));
    metrics.log(app.host_ports(), &app.tele.trace, ScannerMetricScanCycle, &["a", "b"])(HashMap::new());
    assert_eq!(metrics.lifetime(ScannerMetricYield), 1);
    assert_eq!(metrics.lifetime(ScannerMetricCheckMissing), 3);
    assert_eq!(metrics.lifetime(ScannerMetricReadMetadata), 1);
    assert_eq!(metrics.lifetime(ScannerMetricApplyAll), 1);
    assert_eq!(metrics.lifetime(ScannerMetricScanCycle), 1);
    assert_eq!(metrics.last_minute(ScannerMetricApplyAll).n, 1);
    assert_eq!(metrics.last_minute(ScannerMetricScanCycle).n, 0, "a metric beyond the realtime ones keeps no latency");
    assert_eq!(metrics.lifetime(ScannerMetricLast), 0, "there is no counter past the last metric");
    assert_eq!(metrics.last_minute(ScannerMetricLastRealtime).n, 0);
}

#[test]
fn the_metrics_past_the_realtime_ones_are_counted_and_the_untraced_ones_are_not_published() {
    let app = AppState::new();
    let metrics = ScannerMetrics::default();
    // counted and without latency, whatever measures them
    metrics.time(ScannerMetricScanCycle)();
    metrics.time_n(ScannerMetricScanCycle)(2);
    metrics.time_size(ScannerMetricScanCycle)(64);
    metrics.inc_time(ScannerMetricScanCycle, Duration::from_millis(1));
    assert_eq!(metrics.lifetime(ScannerMetricScanCycle), 1 + 2 + 1 + 1);
    // a metric that is no trace metric is not traced
    metrics.log(app.host_ports(), &app.tele.trace, ScannerMetricReadMetadata, &["a"])(HashMap::new());
    assert_eq!(metrics.lifetime(ScannerMetricReadMetadata), 1);
}

#[test]
fn a_scanner_metric_is_named_by_its_variant() {
    assert_eq!(ScannerMetricReadMetadata.to_string(), "ReadMetadata");
    assert_eq!(ScannerMetricScanCycle.string(), "ScanCycle");
    assert_eq!(ScannerMetricLast.string(), "Last");
}

#[tokio::test]
async fn a_trace_metric_is_published_to_the_scanner_subscribers() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    *app.cells.rt.local_node_name.write() = "node1:9000".to_string();
    let (sender, mut received) = tokio::sync::mpsc::channel(4);
    let done = tokio_util::sync::CancellationToken::new();
    app.tele.trace.subscribe(admin_types::TRACE_SCANNER, sender, done.clone(), None).expect("subscribed");

    let custom = HashMap::from([("cycle".to_string(), "7".to_string())]);
    app.scanner.scanner_metrics.log(app.host_ports(), &app.tele.trace, ScannerMetricScanObject, &["drive", "bkt/obj"])(custom);
    let trace = received.recv().await.expect("a trace");
    assert_eq!(trace.node_name, "node1:9000");
    assert_eq!(trace.path, "drive bkt/obj");
    assert_eq!(trace.custom.get("cycle").map(String::as_str), Some("7"));
    done.cancel();
}

#[test]
fn the_ilm_actions_are_counted_by_action_and_none_or_unknown_actions_are_ignored() {
    let metrics = ScannerMetrics::default();
    metrics.time_ilm(lifecycle::NONE_ACTION)(5);
    metrics.time_ilm(lifecycle::ACTION_COUNT)(5);
    metrics.time_ilm(lifecycle::DELETE_ACTION)(2);
    assert_eq!(metrics.lifetime_actions(lifecycle::DELETE_ACTION), 2);
    assert_eq!(metrics.last_minute_actions(lifecycle::DELETE_ACTION).n, 1);
    for action in [lifecycle::NONE_ACTION, lifecycle::ACTION_COUNT] {
        assert_eq!(metrics.lifetime_actions(action), 0);
        assert_eq!(metrics.last_minute_actions(action).n, 0);
    }
}

#[test]
fn the_paths_the_drives_are_scanning_come_and_go_with_their_updaters() {
    let app = AppState::new();
    let metrics = ScannerMetrics::default();
    *app.cells.rt.local_node_name.write() = "node1".to_string();
    assert_eq!(metrics.active_drives(), 0);
    let (update, finish) = metrics.current_path_updater("/drive1", "bucket");
    let (other_update, other_finish) = metrics.current_path_updater("/drive2", "other");
    assert_eq!(metrics.active_drives(), 2);
    update("bucket/dir");
    let mut paths = metrics.get_current_paths(app.host_ports());
    paths.sort();
    assert_eq!(paths, ["node1/drive1/bucket/dir", "node1/drive2/other"]);
    other_update("other/x");
    finish();
    other_finish();
    assert_eq!(metrics.active_drives(), 0);
}

#[test]
fn the_report_lists_the_cycle() {
    let app = AppState::new();
    let metrics = ScannerMetrics::default();
    assert!(metrics.get_cycle().is_none());
    assert_eq!(metrics.report(app.host_ports()).current_cycle, 0);

    let cycle = CurrentScannerCycle { current: 4, next: 5, started: Timestamp::now(), cycle_completed: vec![Timestamp::now()] };
    metrics.set_cycle(Some(&cycle));
    assert_eq!(metrics.get_cycle().unwrap().current, 4);

    let report = metrics.report(app.host_ports());
    assert_eq!(report.current_cycle, 4);
    assert_eq!(report.cycles_completed_at.len(), 1);
    metrics.set_cycle(None);
    assert!(metrics.get_cycle().is_none());
}

#[test]
fn the_report_lists_the_active_paths_and_the_operations_that_happened() {
    let app = AppState::new();
    let metrics = ScannerMetrics::default();
    metrics.time(ScannerMetricApplyAll)();
    metrics.time_ilm(lifecycle::DELETE_ACTION)(3);
    let (update, _finish) = metrics.current_path_updater("/drive1", "bucket");
    update("bucket/dir");

    let report = metrics.report(app.host_ports());
    assert_eq!(report.life_time_ops.get("ApplyAll"), Some(&1));
    assert!(report.last_minute.actions.contains_key("ApplyAll"));
    assert_eq!(report.life_time_ilm.values().copied().sum::<u64>(), 3);
    assert_eq!(report.last_minute.ilm.len(), 1);
    assert_eq!(report.active_paths.len(), 1);
    assert_eq!(metrics.operations[ScannerMetricApplyAll as usize].load(Ordering::SeqCst), 1);
}
