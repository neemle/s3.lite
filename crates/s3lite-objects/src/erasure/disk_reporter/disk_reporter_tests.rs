use super::{DiskInfo, DiskReporter, admin_types};

#[test]
fn a_partially_used_drive_reports_its_fractional_utilization() {
    const TEBIBYTE: u64 = 1024_u64.pow(4);
    let info = DiskInfo { total: 8 * TEBIBYTE, used: TEBIBYTE, free: 7 * TEBIBYTE, ..Default::default() };
    let mut report = admin_types::Disk::default();
    DiskReporter::copy_usage(&mut report, &info);

    assert_eq!((report.total_space, report.used_space, report.available_space), (info.total, info.used, info.free));
    assert_eq!(report.utilization, 12.5);
}

use crate::restore_generation_tests::drive::MetadataDrive;
use crate::*;
use std::sync::Arc;
use std::collections::HashMap;
use s3lite_types::domain::types::last_minute::AccElem;

fn endpoint() -> Endpoint {
    Endpoint { is_local: true, pool_idx: 1, set_idx: 2, disk_idx: 3, ..Default::default() }
}

#[tokio::test]
async fn an_offline_drive_is_reported_without_being_probed() {
    let report = DiskReporter { include_metrics: true }.report(None, &endpoint()).await;

    assert_eq!(report.state, admin_types::DRIVE_STATE_OFFLINE);
    assert_eq!((report.pool_index, report.set_index, report.disk_index), (1, 2, 3));
    assert!(report.local);
    assert!(report.metrics.is_none(), "an offline drive has no metrics to show");
    assert_eq!((report.total_space, report.used_space, report.available_space), (0, 0, 0));
}

#[tokio::test]
async fn a_live_drive_reports_its_usage_and_the_metrics_it_was_asked_for() {
    let drive = MetadataDrive::new(Ok(Vec::new())).with_probe(Ok(DiskInfo {
        total: 100,
        used: 25,
        free: 75,
        id: "disk-uuid".into(),
        ..Default::default()
    }));
    let report = DiskReporter { include_metrics: true }.report(Some(Arc::new(drive)), &endpoint()).await;

    assert_eq!(report.state, admin_types::DRIVE_STATE_OK);
    assert_eq!((report.total_space, report.used_space, report.available_space), (100, 25, 75));
    assert_eq!(report.utilization, 25.0);
    assert_eq!(report.uuid, "disk-uuid");
    assert!(report.heal_info.is_none(), "the drive runs no heal of its own");
    let metrics = report.metrics.expect("the reporter was asked for metrics");
    assert!(metrics.last_minute.is_empty() && metrics.api_calls.is_empty());
}

#[tokio::test]
async fn a_drive_that_refuses_the_probe_is_reported_by_the_reason_it_gave() {
    let drive = MetadataDrive::new(Ok(Vec::new())).with_probe(Err(StorageError::DiskNotFound));
    let report = DiskReporter { include_metrics: false }.report(Some(Arc::new(drive)), &endpoint()).await;

    assert_eq!(report.state, admin_types::DRIVE_STATE_OFFLINE);
    assert!(report.metrics.is_some(), "the empty metric set of a failed probe is still reported");
}

#[tokio::test]
async fn a_drive_shows_the_latency_only_of_the_apis_it_actually_called() {
    let drive = MetadataDrive::new(Ok(Vec::new())).with_probe(Ok(DiskInfo {
        metrics: DiskMetrics {
            last_minute: HashMap::from([
                ("read".to_string(), AccElem { total: 300, size: 12, n: 3 }),
                ("write".to_string(), AccElem { total: 0, size: 0, n: 0 }),
            ]),
            api_calls: HashMap::from([("get".to_string(), 7_u64)]),
            total_waiting: 5,
            total_errors_availability: 1,
            total_errors_timeout: 2,
            ..Default::default()
        },
        ..Default::default()
    }));
    let report = DiskReporter { include_metrics: true }.report(Some(Arc::new(drive)), &endpoint()).await;

    let metrics = report.metrics.expect("the reporter was asked for metrics");
    assert_eq!(metrics.last_minute.len(), 1, "an api that was never called has no average to show");
    let read = metrics.last_minute.get("read").expect("the read latency is reported");
    assert_eq!((read.acc_time, read.count, read.bytes), (300, 3, 12));
    assert_eq!(metrics.api_calls.get("get"), Some(&7_u64));
    assert_eq!(
        (metrics.total_waiting, metrics.total_errors_availability, metrics.total_errors_timeout),
        (5, 1, 2)
    );
}

#[tokio::test]
async fn a_drive_that_is_healing_shows_the_tracker_of_its_heal() {
    let tracker = HealingTracker {
        id: "heal-1".into(),
        heal_id: "op-1".into(),
        pool_index: 1,
        set_index: 2,
        disk_index: 3,
        items_healed: 4,
        items_failed: 1,
        bytes_done: 99,
        ..Default::default()
    };
    let drive = MetadataDrive::new(Ok(Vec::new()))
        .with_probe(Ok(DiskInfo::default()))
        .with_healing(tracker);
    let report = DiskReporter { include_metrics: false }.report(Some(Arc::new(drive)), &endpoint()).await;

    let heal_info = report.heal_info.expect("the drive reports the heal it is running");
    assert_eq!((heal_info.id.as_str(), heal_info.heal_id.as_str()), ("heal-1", "op-1"));
    assert_eq!((heal_info.pool_index, heal_info.set_index, heal_info.disk_index), (1, 2, 3));
    assert_eq!((heal_info.items_healed, heal_info.items_failed, heal_info.bytes_done), (4, 1, 99));
    assert_eq!((heal_info.objects_healed, heal_info.objects_failed), (4, 1), "the deprecated fields mirror the counters");
}
