//! The typed access to the batch services of a process state: the metrics every job writes, and the pool the background starts.
#![warn(unused_must_use)]
use super::*;
use crate::batch_objects_tests::BatchObjects;
use crate::{AppState, BatchJobPoolState, BatchJobRequest};
use s3lite_ctx::Ctx;

// A pool built the way `new_batch_job_pool` builds one, without the supervised loops it starts.
fn pool(app: &'static AppState) -> Arc<BatchJobPool> {
    let (job_ch, job_ch_rx) = tokio::sync::mpsc::channel::<Arc<BatchJobRequest>>(4);
    let (worker_kill_ch, worker_kill_rx) = tokio::sync::mpsc::channel::<()>(1);
    Arc::new(BatchJobPool {
        ctx: Ctx::background(),
        obj_layer: Arc::new(BatchObjects::default()),
        mu: parking_lot::Mutex::new(()),
        job_ch,
        job_ch_rx: Arc::new(tokio::sync::Mutex::new(job_ch_rx)),
        jmu: parking_lot::Mutex::new(BatchJobPoolState::default()),
        worker_kill_ch,
        worker_kill_rx: Arc::new(tokio::sync::Mutex::new(worker_kill_rx)),
        worker_size: std::sync::atomic::AtomicI64::new(0),
        app,
        host: app.host_ports(),
    })
}

fn state() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

#[test]
fn the_job_metrics_are_installed_on_first_use_and_read_from_the_slot_after_that() {
    let app = state();
    let first = app.batch.job_metrics();
    assert!(Arc::ptr_eq(&first, &app.batch.job_metrics()), "every later reader of the same state gets the same metrics");

    let other = state();
    assert!(!Arc::ptr_eq(&first, &other.batch.job_metrics()), "a process state installs its own metrics, never the ones of another");
}

#[test]
fn the_pool_is_the_one_the_background_installed_or_nothing_at_all() {
    let app = state();
    assert!(app.batch.batch_pool().is_none(), "no pool exists before the background was started");

    let started = pool(app);
    app.batch.set_batch_pool(Some(started.clone()));
    assert!(Arc::ptr_eq(&app.batch.batch_pool().expect("the pool of this process state"), &started), "a caller reads the pool the state holds, not a copy of it");

    app.batch.set_batch_pool(None);
    assert!(app.batch.batch_pool().is_none(), "a pool that was taken away is not silently kept");
}

#[test]
fn installing_the_batch_services_keeps_the_metrics_and_starts_no_pool() {
    let app = state();
    let before = app.batch.job_metrics();
    install_batch(&app.batch);

    assert!(Arc::ptr_eq(&before, &app.batch.job_metrics()), "installing is idempotent: the metrics that already exist are kept");
    assert!(app.batch.batch_pool().is_none(), "the pool belongs to the background, not to the install");
}

#[test]
fn the_metrics_view_of_a_process_state_reports_the_job_its_metrics_hold() {
    let metrics = BatchJobMetrics::default();
    metrics.save("rotate-sealed", &BatchJobInfo { job_id: "rotate-sealed".to_string(), keys_refused: 3, failure_reason: "the source is unreachable".to_string(), ..Default::default() });

    let view: &dyn BatchMetricsView = &metrics;
    let report = view.report("rotate-sealed");
    let job = report.jobs.get("rotate-sealed").expect("a collector that asks for a job by its id gets its figures");
    assert_eq!(job.keys_refused, 3, "the counters a job recorded reach the collector that reads them");
    assert_eq!(job.failure_reason, "the source is unreachable", "the reason a job stopped for reaches the collector");
    assert_eq!(job.versions_skipped_locked, Some(0), "a figure the job never touched is reported as zero, not as missing");

    let unknown = view.report("never-submitted");
    assert!(unknown.jobs.is_empty(), "a job nobody submitted has no figures to report");
}
