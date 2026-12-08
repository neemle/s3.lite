//! The figures a batch job reports while it runs: how two reports are merged, what the legacy wire shape looks like, and
//! which fields the wire leaves out.
use super::*;
use crate::admin_types;
use s3lite_time::Timestamp;
use std::collections::HashMap;

fn earlier() -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000, 0)
}

fn later() -> Timestamp {
    Timestamp::from_secs_nanos(1_800_000_000, 0)
}

fn job(last_update: Timestamp) -> BatchJobStatusMetric {
    BatchJobStatusMetric { job_metric: admin_types::JobMetric { last_update, ..Default::default() }, ..Default::default() }
}

#[test]
fn a_batch_job_failure_keeps_its_code_its_text_and_the_status_it_is_answered_with() {
    let failure = BatchReplicationJobError::new("NoSuchKey", "the manifest names no such key".to_string(), ::http::StatusCode::NOT_FOUND);
    assert_eq!(failure.http_status_code, 404);
    assert_eq!(failure.error(), "the manifest names no such key");
    assert_eq!(failure.to_string(), failure.error(), "the failure is shown as its own text");

    assert_eq!(BatchError::NoSuchJob.to_string(), "no such job");
    assert_eq!(BatchError::InvalidBatchJobManifest.to_string(), "invalid batch job manifest");
}

#[test]
fn merging_nothing_changes_nothing_and_a_later_report_wins_the_collection_time() {
    let mut left = RealtimeMetrics::default();
    left.aggregated.batch_jobs = Some(BatchJobMetricsReport { collected_at: earlier(), jobs: HashMap::from([("job1".to_string(), job(earlier()))]) });
    left.merge(None);
    assert_eq!(left.aggregated.batch_jobs.as_ref().unwrap().collected_at, earlier(), "a report of nothing keeps the figures");

    let right = RealtimeMetrics {
        aggregated: RealtimeMetricGroups {
            batch_jobs: Some(BatchJobMetricsReport { collected_at: later(), jobs: HashMap::from([("job2".to_string(), job(later()))]) }),
            ..Default::default()
        },
        ..Default::default()
    };
    left.merge(Some(&right));
    let merged = left.aggregated.batch_jobs.unwrap();
    assert_eq!(merged.collected_at, later(), "the later collection time is kept");
    assert_eq!(merged.jobs.len(), 2, "a job the left report never saw is added");
    assert_eq!(merged.jobs["job1"].job_metric.last_update, earlier());
}

#[test]
fn a_job_that_was_updated_later_is_not_replaced_by_an_older_report_of_it() {
    let mut left = RealtimeMetrics {
        aggregated: RealtimeMetricGroups { batch_jobs: Some(BatchJobMetricsReport { collected_at: earlier(), jobs: HashMap::from([("job1".to_string(), job(later()))]) }), ..Default::default() },
        ..Default::default()
    };
    let right = RealtimeMetrics {
        aggregated: RealtimeMetricGroups { batch_jobs: Some(BatchJobMetricsReport { collected_at: later(), jobs: HashMap::from([("job1".to_string(), job(earlier()))]) }), ..Default::default() },
        ..Default::default()
    };
    left.merge(Some(&right));
    assert_eq!(left.aggregated.batch_jobs.unwrap().jobs["job1"].job_metric.last_update, later(), "the newer status of the job survives the older report");
}

#[test]
fn the_report_of_a_host_is_copied_into_the_merged_report() {
    let mut left = RealtimeMetrics::default();
    let right = RealtimeMetrics { by_host: HashMap::from([("host1".to_string(), RealtimeMetricGroups::default())]), ..Default::default() };
    left.merge(Some(&right));
    assert!(left.by_host.contains_key("host1"));
}

#[test]
fn the_legacy_shape_carries_the_groups_of_the_hosts_only_when_there_are_any() {
    let without_hosts = RealtimeMetrics { aggregated: RealtimeMetricGroups { batch_jobs: Some(BatchJobMetricsReport { collected_at: earlier(), jobs: HashMap::from([("job1".to_string(), job(earlier()))]) }), ..Default::default() }, ..Default::default() };
    let legacy = without_hosts.legacy();
    assert!(legacy.by_host.is_empty(), "no host reported, so the legacy map stays empty");
    assert_eq!(legacy.aggregated.batch_jobs.as_ref().unwrap().jobs.len(), 1, "the batch jobs of the aggregate go into the legacy shape");

    let with_hosts = RealtimeMetrics { by_host: HashMap::from([("host1".to_string(), RealtimeMetricGroups { batch_jobs: Some(BatchJobMetricsReport::default()), ..Default::default() })]), ..Default::default() };
    let legacy = with_hosts.legacy();
    assert_eq!(legacy.by_host.len(), 1, "the groups of every host are converted");
    assert!(legacy.by_host[&"host1".to_string()].batch_jobs.is_some());
}

#[test]
fn the_wire_shape_names_the_hosts_in_order_and_leaves_out_the_fields_that_are_empty() {
    let metrics = RealtimeMetrics {
        realtime_metrics: admin_types::RealtimeMetrics { errors: vec!["a disk failed".to_string()], final_: true, ..Default::default() },
        by_host: HashMap::from([("zeta".to_string(), RealtimeMetricGroups::default()), ("alpha".to_string(), RealtimeMetricGroups::default())]),
        ..Default::default()
    };
    let wire = serde_json::to_string(&metrics).unwrap();
    assert!(wire.contains("\"final\":true"));
    assert!(!wire.contains("by_disk"), "no disk reported anything");
    assert!(wire.find("\"alpha\"").unwrap() < wire.find("\"zeta\"").unwrap(), "the hosts are written in order, as the reference encoder does");

    let back: RealtimeMetrics = serde_json::from_str(r#"{"errors":null,"hosts":null,"by_disk":null,"final":true,"aggregated":null,"by_host":null}"#).unwrap();
    assert!(back.realtime_metrics.final_, "a null member is read as an empty one");
    assert!(back.by_host.is_empty());
}

#[test]
fn a_job_metric_that_hides_nothing_shows_every_field_and_one_that_does_hides_them() {
    let wire = serde_json::to_string(&BatchJobStatusMetric::default()).unwrap();
    for name in ["keysRefused", "failureReason", "pausedReason", "versionsSkippedLocked"] {
        assert!(!wire.contains(name), "{name} is empty, so it is left out");
    }

    let filled = BatchJobStatusMetric { versions_skipped_locked: Some(3), keys_refused: 2, failure_reason: "a manifest line was refused".to_string(), paused_reason: "the operator paused it".to_string(), ..Default::default() };
    let wire = serde_json::to_string(&filled).unwrap();
    assert!(wire.contains("\"keysRefused\":2"));
    let back: BatchJobStatusMetric = serde_json::from_str(&wire).unwrap();
    assert_eq!((back.keys_refused, back.failure_reason.as_str(), back.paused_reason.as_str()), (2, "a manifest line was refused", "the operator paused it"));
    assert_eq!(back.versions_skipped_locked, Some(3));
}

#[test]
fn disk_metrics_are_serialized_in_disk_name_order() {
    let disks = HashMap::from([
        ("/volumes/zeta".into(), admin_types::DiskMetric { n_disks: 1, offline: 1, ..Default::default() }),
        ("/volumes/alpha".into(), admin_types::DiskMetric { n_disks: 1, ..Default::default() }),
    ]);
    let metrics = RealtimeMetrics {
        realtime_metrics: admin_types::RealtimeMetrics { by_disk: disks, ..Default::default() },
        ..Default::default()
    };
    let wire = serde_json::to_string(&metrics).unwrap();
    assert!(wire.find("\"/volumes/alpha\"").unwrap() < wire.find("\"/volumes/zeta\"").unwrap());
    let restored: RealtimeMetrics = serde_json::from_str(&wire).unwrap();
    assert_eq!(restored.realtime_metrics.by_disk["/volumes/zeta"].offline, 1);
    assert_eq!(restored.realtime_metrics.by_disk["/volumes/alpha"].offline, 0);
}

#[test]
fn the_first_batch_report_populates_an_empty_aggregate() {
    let remote = RealtimeMetrics {
        aggregated: RealtimeMetricGroups {
            batch_jobs: Some(BatchJobMetricsReport {
                collected_at: later(),
                jobs: HashMap::from([("backup-session".into(), job(earlier()))]),
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut combined = RealtimeMetrics::default();
    combined.merge(Some(&remote));
    let jobs = combined.aggregated.batch_jobs.unwrap();
    assert_eq!(jobs.collected_at, later());
    assert_eq!(jobs.jobs["backup-session"].job_metric.last_update, earlier());
}

#[test]
fn a_process_without_the_batch_service_reports_no_job() {
    let report = EmptyBatchMetrics.report("");
    assert!(report.jobs.is_empty());
    assert!(report.collected_at.is_zero());
}

#[test]
fn a_report_keeps_its_newer_collection_time_and_serializes_jobs_in_id_order() {
    let current = BatchJobMetricsReport {
        collected_at: later(),
        jobs: HashMap::from([("zeta".into(), job(later()))]),
    };
    let older = BatchJobMetricsReport {
        collected_at: earlier(),
        jobs: HashMap::from([("alpha".into(), job(earlier()))]),
    };
    let metrics = |report| RealtimeMetrics {
        aggregated: RealtimeMetricGroups { batch_jobs: Some(report), ..Default::default() },
        ..Default::default()
    };
    let mut combined = metrics(current);
    combined.merge(Some(&metrics(older)));
    let report = combined.aggregated.batch_jobs.unwrap();
    assert_eq!(report.collected_at, later());
    let wire = serde_json::to_string(&report).unwrap();
    assert!(wire.find("\"alpha\"").unwrap() < wire.find("\"zeta\"").unwrap());
    let restored: BatchJobMetricsReport = serde_json::from_str(&wire).unwrap();
    assert_eq!(restored.jobs["alpha"].job_metric.last_update, earlier());
    assert_eq!(restored.jobs["zeta"].job_metric.last_update, later());
}
