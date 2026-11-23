use s3lite_service_core::cmd::{MetricValues, MetricsCache, load_cpu_metrics};
use std::collections::HashMap;
use s3lite_types::reloc::erasure::{HealthResult, HealthResultESHealth};
use crate::{load_cluster_erasure_set_metrics, load_cluster_notification_metrics, load_ilm_metrics};
use s3lite_ctx::Ctx;
use crate::metrics_v3::tests::reported_when::{app, blank_cache, fixed, group_values, values};

#[test]
fn a_cpu_without_load_or_times_reports_neither() {
    let mut metrics = group_values("/system/cpu");
    load_cpu_metrics(&app().tele, &Ctx::background(), &mut metrics, &blank_cache()).unwrap();
    assert!(metrics.values.is_empty());
}

fn set_health(pool: i32, healthy_drives: i32, healing_drives: i32) -> HealthResultESHealth {
    HealthResultESHealth { pool_id: pool, set_id: 0, healthy: healthy_drives >= 3, healthy_drives, healing_drives, read_quorum: 2, write_quorum: 3, ..Default::default() }
}

fn erasure_set_descriptors() -> MetricValues {
    group_values("/cluster/erasure-set")
}

fn erasure_set_sample(metrics: &MetricValues, name: &str, pool: &str) -> Option<f64> {
    metrics.values.get(name)?.iter().find(|sample| sample.labels["pool_id"] == pool).map(|sample| sample.value)
}

#[test]
fn an_erasure_set_without_the_drives_for_its_quorum_cannot_read_or_write() {
    let health = HealthResult { healthy: false, write_quorum: 3, es_health: vec![set_health(0, 4, 0), set_health(1, 1, 1), set_health(2, 2, 1)], ..Default::default() };
    let cache = MetricsCache { eset_health_result: fixed(health), ..blank_cache() };
    let mut metrics = erasure_set_descriptors();
    load_cluster_erasure_set_metrics(&Ctx::background(), &mut metrics, &cache).unwrap();
    assert!(values(&metrics, "overall_health").is_empty(), "an unhealthy cluster reports 0, which is not exported");
    assert_eq!(erasure_set_sample(&metrics, "read_health", "0"), Some(1.0));
    assert_eq!(erasure_set_sample(&metrics, "read_health", "1"), None, "one drive of the two needed to read");
    assert_eq!(erasure_set_sample(&metrics, "read_health", "2"), Some(1.0));
    assert_eq!(erasure_set_sample(&metrics, "write_health", "1"), None, "one drive and one healing of the three needed to write");
    assert_eq!(erasure_set_sample(&metrics, "write_health", "2"), Some(1.0), "two drives and one healing make the three");
    assert_eq!(erasure_set_sample(&metrics, "write_tolerance", "0"), Some(1.0));
    assert_eq!(erasure_set_sample(&metrics, "read_tolerance", "2"), None, "no spare drive");
    assert_eq!(erasure_set_sample(&metrics, "healing_drives_count", "2"), Some(1.0));
}

#[test]
fn the_lifecycle_group_reports_the_incomplete_expiries_by_reason_and_the_queues_when_they_exist() {
    let app = app();
    app.ilm.ilm_incomplete.add("locked");
    app.ilm.ilm_incomplete.add("locked");
    app.ilm.ilm_incomplete.add("budget");
    let mut metrics = group_values("/ilm");
    load_ilm_metrics(&app.ilm, &app.scanner, &Ctx::background(), &mut metrics, &blank_cache()).unwrap();
    let reasons: HashMap<&str, f64> = metrics.values["expiry_incomplete_total"].iter().map(|sample| (sample.labels["reason"].as_str(), sample.value)).collect();
    assert_eq!(reasons, HashMap::from([("locked", 2.0), ("budget", 1.0)]));
    assert!(values(&metrics, "expiry_pending_tasks").is_empty(), "no expiry state is up");
}

#[test]
fn a_node_without_event_notifier_and_without_replication_has_no_notification_and_no_replication_metrics() {
    let app = app();
    let mut metrics = group_values("/notification");
    load_cluster_notification_metrics(&app.notify, &Ctx::background(), &mut metrics, &blank_cache()).unwrap();
    assert!(metrics.values.is_empty());
}
