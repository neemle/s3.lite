use s3lite_service_core::cmd::{MetricValues, MetricsCache, load_cpu_metrics};
use std::collections::HashMap;
use s3lite_types::reloc::erasure::{HealthResult, HealthResultESHealth};
use crate::{load_cluster_erasure_set_metrics, load_cluster_notification_metrics, load_ilm_metrics};
use s3lite_ctx::Ctx;
use crate::metrics_v3::tests::{load_plain, reported_when::{app, blank_cache, fixed, group_values, values}};

#[test]
fn registered_system_groups_sample_the_local_node() {
    use std::sync::atomic::Ordering;

    let app = app();
    *app.cells.rt.local_node_name.write() = "metrics-node:9000".into();
    *app.cells.rt.srv_addr.write() = ":9000".into();
    app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    app.tele.conn_stats.inc_internode_input_bytes(33);
    let internode = load_plain(app, "/system/network/internode");
    assert_eq!(values(&internode, "recv_bytes_total"), [33.0]);

    let cpu = crate::new_cpu_metrics_cache(app).get_value().unwrap();
    assert!(cpu.cpu_count > 0);
    let cpu_metrics = load_plain(app, "/system/cpu");
    assert!(!cpu_metrics.values.is_empty());

    let memory = crate::new_memory_metrics_cache(app).get_value().unwrap();
    assert_eq!(memory.node_common.addr, "metrics-node:9000");
    assert!(memory.total > 0);
    let process = load_plain(app, "/system/process");
    assert_eq!(values(&process, "start_time_seconds").len(), 1);
}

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

struct LifecycleWorkers;

s3lite_service_core::impl_hub_any!(LifecycleWorkers);

impl crate::ExpiryStateHandle for LifecycleWorkers {
    fn figures(&self) -> crate::ExpiryFigures {
        crate::ExpiryFigures { pending_tasks: 11, missed_tasks: 3, missed_free_versions: 2, missed_tier_journal_tasks: 1, workers: 4 }
    }

    fn set_worker_count(self: std::sync::Arc<Self>, _: i32) {
        panic!("the metrics collectors must only read worker statistics");
    }
}

impl crate::TransitionStateHandle for LifecycleWorkers {
    fn pending_tasks(&self) -> usize { 17 }
    fn active_tasks(&self) -> i64 { 5 }
    fn missed_immediate_tasks(&self) -> i64 { 2 }

    fn set_worker_count(self: std::sync::Arc<Self>, _: i32) {
        panic!("the metrics collectors must only read worker statistics");
    }
}

#[tokio::test]
async fn v2_and_v3_ilm_collectors_publish_worker_backlog_and_missed_work() {
    let app = app();
    let workers = std::sync::Arc::new(LifecycleWorkers);
    app.ilm.expiry_state.svc_set(Some(workers.clone()));
    app.ilm.transition_state.svc_set(Some(workers));
    let v3 = load_plain(app, "/ilm");
    for (name, count) in [
        ("expiry_pending_tasks", 11.0),
        ("transition_pending_tasks", 17.0),
        ("transition_active_tasks", 5.0),
        ("transition_missed_immediate_tasks", 2.0),
    ] {
        assert_eq!(values(&v3, name), [count], "{name}");
    }

    let v2 = crate::get_ilm_node_metrics(app).get_value().await;
    let series: HashMap<_, _> = v2.iter().map(|metric| (metric.description.name.as_ref(), metric.value)).collect();
    assert_eq!(series["expiry_pending_tasks"], 11.0);
    assert_eq!(series["transition_pending_tasks"], 17.0);
    assert_eq!(series["transition_active_tasks"], 5.0);
    assert_eq!(series["expiry_missed_tasks"], 3.0);
}

#[test]
fn a_node_without_event_notifier_and_without_replication_has_no_notification_and_no_replication_metrics() {
    let app = app();
    let mut metrics = group_values("/notification");
    load_cluster_notification_metrics(&app.notify, &Ctx::background(), &mut metrics, &blank_cache()).unwrap();
    assert!(metrics.values.is_empty());
}

#[test]
fn v3_internode_network_counters_are_exported_only_for_a_distributed_node() {
    let app = app();
    app.tele.conn_stats.inc_internode_input_bytes(33);
    app.tele.conn_stats.inc_internode_output_bytes(44);
    let ctx = Ctx::background();
    let cache = blank_cache();
    let mut metrics = group_values("/system/network/internode");
    crate::load_network_internode_metrics(app.host_ports(), &app.tele, &ctx, &mut metrics, &cache).unwrap();
    assert!(metrics.values.is_empty());

    app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    crate::load_network_internode_metrics(app.host_ports(), &app.tele, &ctx, &mut metrics, &cache).unwrap();
    assert_eq!(values(&metrics, "sent_bytes_total"), [44.0]);
    assert_eq!(values(&metrics, "recv_bytes_total"), [33.0]);
}

#[tokio::test]
async fn distributed_process_metrics_report_read_and_write_locks_after_the_locker_starts() {
    use crate::internal::dsync::LockArgs;
    use std::sync::{Arc, atomic::Ordering};
    use std::time::Duration;

    let app = app();
    let ctx = Ctx::background();
    let cache = blank_cache();
    let collect = || {
        let mut metrics = group_values("/system/process");
        crate::load_process_metrics(&app.infra, &app.life, app.host_ports(), &ctx, &mut metrics, &cache).unwrap();
        metrics
    };
    assert!(values(&collect(), "locks_read_total").is_empty());
    app.cells.rt.is_dist_erasure.store(true, Ordering::SeqCst);
    assert!(values(&collect(), "locks_write_total").is_empty());

    let locker = Arc::new(crate::new_local_locker(app));
    let args = |name: &str| LockArgs { uid: name.into(), resources: vec![name.into()], ..Default::default() };
    assert!(locker.r_lock(ctx.to_token(), args("photos/read")).await.unwrap());
    assert!(locker.lock_exclusive(ctx.to_token(), args("photos/write")).await.unwrap());
    locker.expire_old_locks(Duration::from_secs(60));
    app.infra.lock_server.svc_set(Some(locker));
    let metrics = collect();
    assert_eq!(values(&metrics, "locks_read_total"), [1.0]);
    assert_eq!(values(&metrics, "locks_write_total"), [1.0]);
}
