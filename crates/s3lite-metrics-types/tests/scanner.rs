//! The counters of the scanner: what each way of recording adds, what is traced and what the report says.

use std::collections::HashMap;
use std::time::Duration;

use s3lite_admin_types::{TRACE_SCANNER, TraceInfo, TraceType};
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_host_ports::HostBed;
use s3lite_kernel::domain::kernel::pubsub;
use s3lite_metrics_types::{ScannerMetric, ScannerMetrics};
use s3lite_types::reloc::usage_cache::CurrentScannerCycle;
use tokio_util::sync::CancellationToken;

use ScannerMetric::{
    ScannerMetricLast, ScannerMetricReadMetadata, ScannerMetricScanCycle, ScannerMetricScanFolder,
    ScannerMetricScanObject,
};

#[test]
fn every_way_of_recording_adds_to_the_counters() {
    let metrics = ScannerMetrics::default();
    metrics.time(ScannerMetricReadMetadata)();
    metrics.time_n(ScannerMetricReadMetadata)(3);
    metrics.time_size(ScannerMetricReadMetadata)(100);
    metrics.inc_time(ScannerMetricReadMetadata, Duration::from_millis(5));
    assert_eq!(metrics.lifetime(ScannerMetricReadMetadata), 6);
    assert_eq!(metrics.last_minute(ScannerMetricReadMetadata).n, 4);
    // the metrics past the realtime ones count without latencies
    metrics.time(ScannerMetricScanFolder)();
    metrics.time_n(ScannerMetricScanFolder)(1);
    metrics.time_size(ScannerMetricScanFolder)(1);
    metrics.inc_time(ScannerMetricScanFolder, Duration::from_millis(1));
    assert_eq!(metrics.lifetime(ScannerMetricScanFolder), 4);
    assert_eq!(metrics.last_minute(ScannerMetricScanFolder).n, 0);
    assert_eq!(metrics.lifetime(ScannerMetricLast), 0);
    assert_eq!(metrics.life_time_operations().len(), 2);
    assert_eq!(metrics.last_minute_operations().len(), 1);
}

#[test]
fn lifecycle_actions_are_counted_by_their_versions() {
    let metrics = ScannerMetrics::default();
    metrics.time_ilm(lifecycle::DELETE_ACTION)(2);
    for ignored in [lifecycle::NONE_ACTION, lifecycle::ACTION_COUNT] {
        metrics.time_ilm(ignored)(9);
        assert_eq!(metrics.lifetime_actions(ignored), 0);
        assert_eq!(metrics.last_minute_actions(ignored).n, 0);
    }
    assert_eq!(metrics.lifetime_actions(lifecycle::DELETE_ACTION), 2);
    let lifetime: Vec<u64> = metrics.life_time_lifecycle_actions().into_values().collect();
    assert_eq!(lifetime, [2]);
    assert_eq!(metrics.last_minute_lifecycle_actions(1).len(), 1);
}

#[test]
fn the_report_names_the_cycle_the_paths_and_the_actions() {
    let bed = HostBed::new();
    let metrics = ScannerMetrics::default();
    let empty = metrics.report(bed.ports());
    assert!(empty.active_paths.is_empty() && empty.life_time_ilm.is_empty());
    let (update, done) = metrics.current_path_updater("drive1", "bucket");
    update("bucket/object");
    metrics.set_cycle(Some(&CurrentScannerCycle {
        current: 7,
        ..Default::default()
    }));
    metrics.time_ilm(lifecycle::DELETE_ACTION)(1);
    metrics.time(ScannerMetricReadMetadata)();
    let report = metrics.report(bed.ports());
    assert_eq!((report.current_cycle, metrics.active_drives()), (7, 1));
    assert!(
        report.active_paths[0].ends_with("drive1/bucket/object"),
        "{:?}",
        report.active_paths
    );
    assert_eq!((report.life_time_ops.len(), report.last_minute.ilm.len()), (1, 1));
    done();
    metrics.set_cycle(None);
    assert_eq!(metrics.active_drives(), 0);
    assert!(metrics.get_cycle().is_none() && metrics.get_current_paths(bed.ports()).is_empty());
}

#[tokio::test]
async fn a_subscriber_is_told_of_the_traced_operations() {
    let bed = HostBed::new();
    let metrics = ScannerMetrics::default();
    let trace = pubsub::new::<TraceInfo, TraceType>(1);
    metrics.log(bed.ports(), &trace, ScannerMetricScanCycle, &["before"])(HashMap::new());
    let (sender, mut receiver) = tokio::sync::mpsc::channel(4);
    let done = CancellationToken::new();
    trace
        .subscribe(TRACE_SCANNER, sender, done.clone(), None)
        .expect("subscribed");
    // the realtime metrics below the trace ones are only counted
    metrics.log(bed.ports(), &trace, ScannerMetricReadMetadata, &[])(HashMap::new());
    metrics.log(bed.ports(), &trace, ScannerMetricScanObject, &["bucket", "object"])(HashMap::new());
    let told = receiver.recv().await.expect("a trace");
    assert_eq!(told.path, "bucket object");
    assert!(receiver.try_recv().is_err());
    assert_eq!(metrics.lifetime(ScannerMetricScanCycle), 1);
    assert_eq!(metrics.last_minute(ScannerMetricScanObject).n, 1);
    assert_eq!(ScannerMetricScanObject.to_string(), ScannerMetricScanObject.string());
    done.cancel();
}
