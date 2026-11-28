//! The v2 metrics of the local drives, of the erasure sets and of the batch jobs, built from the reports of their
//! services.


use crate::metrics_v2::metrics_cluster::{batch_job_progress, erasure_set_health_metrics};
use super::*;
use std::collections::HashMap;
use s3lite_types::reloc::erasure::HealthResultESHealth;
use crate::cmd::MetricV2;
use s3lite_admin_types as admin_types;
fn disk(metrics: Option<admin_types::DiskMetrics>) -> admin_types::Disk {
    admin_types::Disk { drive_path: "/mnt/d1".to_string(), used_space: 40, available_space: 60, total_space: 100, free_inodes: 9, metrics, ..Default::default() }
}

fn drive_value(metrics: &[MetricV2], name: &str) -> f64 {
    metrics.iter().find(|metric| metric.description.name == name).unwrap_or_else(|| panic!("no {name}")).value
}

#[test]
fn a_drive_without_error_counters_reports_its_capacity() {
    let metrics = local_drive_metrics(&disk(None));
    assert_eq!(metrics.len(), 4);
    assert!(metrics.iter().all(|metric| metric.variable_labels == HashMap::from([("drive".to_string(), "/mnt/d1".to_string())])));
    assert_eq!((drive_value(&metrics, "used_bytes"), drive_value(&metrics, "free_bytes"), drive_value(&metrics, "total_bytes"), drive_value(&metrics, "free_inodes")), (40.0, 60.0, 100.0, 9.0));
}

#[test]
fn a_drive_that_counts_errors_reports_them_and_the_latency_of_each_api() {
    let counters = admin_types::DiskMetrics {
        total_errors_availability: 7,
        total_errors_timeout: 3,
        total_waiting: 2,
        last_minute: HashMap::from([("ReadFile".to_string(), admin_types::TimedAction { count: 4, acc_time: 8_000_000, ..Default::default() })]),
        ..Default::default()
    };
    let metrics = local_drive_metrics(&disk(Some(counters)));
    assert_eq!(metrics.len(), 9);
    assert_eq!(drive_value(&metrics, "errors_timeout"), 3.0);
    assert_eq!(drive_value(&metrics, "errors_ioerror"), 4.0, "the availability errors that were no timeouts");
    assert_eq!(drive_value(&metrics, "errors_availability"), 7.0);
    assert_eq!(drive_value(&metrics, "io_waiting"), 2.0);
    let latency = metrics.last().unwrap();
    assert_eq!(latency.value, 2_000.0, "the average of 4 calls that took 8ms together, in microseconds");
    assert_eq!(latency.variable_labels["api"], "storage.ReadFile");
    assert_eq!(latency.variable_labels["drive"], "/mnt/d1");
}

fn set_health(healthy: bool) -> HealthResultESHealth {
    HealthResultESHealth { pool_id: 1, set_id: 2, healthy, healthy_drives: 3, healing_drives: 1, read_quorum: 2, write_quorum: 3, ..Default::default() }
}

#[test]
fn an_erasure_set_reports_its_quorums_drives_and_health_labelled_with_pool_and_set() {
    let metrics = erasure_set_health_metrics(&set_health(true));
    assert_eq!(metrics.iter().map(|metric| metric.value).collect::<Vec<_>>(), [2.0, 3.0, 3.0, 1.0, 1.0]);
    assert!(metrics.iter().all(|metric| metric.variable_labels == HashMap::from([("pool".to_string(), "1".to_string()), ("set".to_string(), "2".to_string())])));
    assert_eq!(erasure_set_health_metrics(&set_health(false)).last().unwrap().value, 0.0);
}

fn job(job_type: &str) -> admin_types::JobMetric {
    let replicate = admin_types::ReplicateInfo { bucket: "src".to_string(), objects: 5, objects_failed: 1, ..Default::default() };
    let key_rotate = admin_types::KeyRotationInfo { bucket: "rot".to_string(), objects: 6, objects_failed: 2, ..Default::default() };
    let expired = admin_types::ExpirationInfo { bucket: "exp".to_string(), objects: 7, objects_failed: 3, ..Default::default() };
    admin_types::JobMetric { job_type: job_type.to_string(), replicate: Some(replicate), key_rotate: Some(key_rotate), expired: Some(expired), ..Default::default() }
}

#[test]
fn the_progress_of_a_batch_job_is_that_of_its_own_kind() {
    assert_eq!(batch_job_progress(&job("replicate")), (5.0, 1.0, "src".to_string()));
    assert_eq!(batch_job_progress(&job("keyrotate")), (6.0, 2.0, "rot".to_string()));
    assert_eq!(batch_job_progress(&job("expire")), (7.0, 3.0, "exp".to_string()));
}

#[test]
fn a_batch_job_of_an_unknown_kind_or_without_progress_reports_nothing_done() {
    assert_eq!(batch_job_progress(&job("catalog")), (0.0, 0.0, String::new()));
    let bare = admin_types::JobMetric { job_type: "replicate".to_string(), ..Default::default() };
    assert_eq!(batch_job_progress(&bare), (0.0, 0.0, String::new()));
}

struct BatchJobs(crate::BatchJobMetricsReport);

s3lite_service_core::impl_hub_any!(BatchJobs);

impl crate::BatchMetricsView for BatchJobs {
    fn report(&self, job_id: &str) -> crate::BatchJobMetricsReport {
        assert!(job_id.is_empty());
        self.0.clone()
    }
}

#[tokio::test]
async fn batch_replication_progress_is_exported_with_the_source_bucket_and_job_id() {
    use crate::{AppState, BatchJobMetricsReport, BatchJobStatusMetric, MetricsGroupOpts, get_batch_jobs_metrics};
    use std::sync::Arc;

    let app = Box::leak(Box::new(AppState::new()));
    let job = admin_types::JobMetric {
        job_type: "replicate".into(),
        job_id: "replicate-1".into(),
        replicate: Some(admin_types::ReplicateInfo {
            bucket: "photos".into(), objects: 5, objects_failed: 1, ..Default::default()
        }),
        ..Default::default()
    };
    let report = BatchJobMetricsReport {
        jobs: HashMap::from([("replicate-1".into(), BatchJobStatusMetric { job_metric: job, ..Default::default() })]),
        ..Default::default()
    };
    app.batch.batch_jobs_metrics.svc_set(Some(Arc::new(BatchJobs(report))));
    let samples = get_batch_jobs_metrics(app, MetricsGroupOpts::default()).get_value().await;
    assert_eq!(samples.len(), 2);
    assert_eq!((samples[0].description.name.as_ref(), samples[0].value), ("replicate_objects", 5.0));
    assert_eq!((samples[1].description.name.as_ref(), samples[1].value), ("replicate_objects_failed", 1.0));
    assert!(samples.iter().all(|sample| sample.variable_labels["bucket"] == "photos"));
    assert!(samples.iter().all(|sample| sample.variable_labels["jobId"] == "replicate-1"));
}
