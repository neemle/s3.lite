//! The in-memory status of the batch jobs the server knows about.
#![warn(unused_must_use)]
use super::*;
use crate::BATCH_JOB_METRIC_EXPIRE;
use anyhow::anyhow;
use std::sync::Arc;

fn record(job_id: &str, complete: bool) -> BatchJobInfo {
    BatchJobInfo { job_id: job_id.to_string(), complete, ..Default::default() }
}

#[test]
fn an_empty_job_id_answers_with_every_job_the_server_holds() {
    let metrics = BatchJobMetrics::default();
    metrics.save("job-1", &record("job-1", false));
    metrics.save("job-2", &record("job-2", true));

    let report = metrics.report("");
    assert_eq!(report.jobs.len(), 2);
    assert_eq!(report.jobs["job-1"].job_metric.job_id, "job-1");
    assert!(report.jobs["job-2"].job_metric.complete, "the status says the job finished");
}

#[test]
fn one_job_id_answers_with_that_job_alone() {
    let metrics = BatchJobMetrics::default();
    metrics.save("job-1", &record("job-1", false));
    metrics.save("job-2", &record("job-2", true));

    let report = metrics.report("job-1");
    assert_eq!(report.jobs.len(), 1);
    assert_eq!(report.jobs["job-1"].job_metric.job_id, "job-1");
}

#[test]
fn a_job_the_server_does_not_know_answers_with_nothing() {
    let report = BatchJobMetrics::default().report("job-9");
    assert!(report.jobs.is_empty(), "an unknown job is not reported as an empty one");

    let taken = BatchJobMetrics::default().report("");
    assert!(taken.collected_at.is_after(Timestamp::default()), "the answer is still stamped with when it was taken");
}

#[test]
fn the_status_of_a_job_carries_why_it_stopped_and_what_it_skipped() {
    let metrics = BatchJobMetrics::default();
    let mut info = record("job-1", false);
    info.keys_refused = 2;
    info.versions_skipped_locked = 1;
    info.failure_reason = "the credential that submitted the batch job is no longer valid".to_string();
    info.paused_reason = "object listing unavailable: disk is not reachable".to_string();
    metrics.save("job-1", &info);

    let status = metrics.report("job-1").jobs["job-1"].clone();
    assert_eq!(status.keys_refused, 2);
    assert_eq!(status.versions_skipped_locked, Some(1));
    assert_eq!(status.failure_reason, "the credential that submitted the batch job is no longer valid");
    assert_eq!(status.paused_reason, "object listing unavailable: disk is not reachable");
}

#[test]
fn forgetting_a_job_takes_it_out_of_every_later_answer() {
    let metrics = BatchJobMetrics::default();
    metrics.save("job-1", &record("job-1", false));
    metrics.delete("job-1");
    assert!(metrics.report("").jobs.is_empty());
    metrics.delete("job-that-was-never-there");
    assert!(metrics.report("").jobs.is_empty(), "forgetting a job that is not there changes nothing");
}

#[test]
fn the_trace_of_a_run_is_handed_to_the_code_that_walks_the_versions() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let metrics = BatchJobMetrics::default();
    let publish = metrics.trace(app, BATCH_JOB_METRIC_EXPIRE, "clean-logs", 1);

    let object = ObjectInfo { name: "logs/2024-11.txt".to_string(), version_id: "v-3".to_string(), ..Default::default() };
    publish(&object, None);
    publish(&object, Some(&anyhow!("the version is locked")));
}
use crate::batch_objects_tests::BatchObjects;
use crate::BatchJobExpire;

/// An expire job and the state of its finished run.
fn finished_job() -> (BatchJobRequest, BatchJobInfo) {
    let job = BatchJobRequest { id: "job-1".to_string(), expire: Some(BatchJobExpire { bucket: "photos".to_string(), ..Default::default() }), ..Default::default() };
    let info = BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), complete: true, ..Default::default() };
    (job, info)
}

#[tokio::test]
async fn the_reports_in_the_meta_volume_are_read_back_into_the_metrics_on_startup() {
    let store = Arc::new(BatchObjects::default());
    let (job, mut info) = finished_job();
    info.update_after(&Ctx::background(), &*store, Duration::ZERO, &job).await.expect("the report of a finished run is written");
    let path = info.get_job_report_path().expect("an expire job writes an expire report");
    *store.listed.lock().unwrap() = vec![ObjectInfo { name: path, ..Default::default() }];

    let metrics = BatchJobMetrics::default();
    metrics.init(&Ctx::background(), &*store).await.expect("the startup load ends");

    let report = metrics.report("");
    assert!(report.jobs.contains_key("job-1"), "the metrics of a job whose report is on disk are known again after a restart");
}

#[tokio::test]
async fn a_report_that_is_no_longer_in_the_meta_volume_is_left_out_without_an_error() {
    let store = Arc::new(BatchObjects::default());
    let (_, info) = finished_job();
    let path = info.get_job_report_path().expect("an expire job writes an expire report");
    *store.listed.lock().unwrap() = vec![ObjectInfo { name: path, ..Default::default() }];

    let metrics = BatchJobMetrics::default();
    metrics.init(&Ctx::background(), &*store).await.expect("a report that went away is not a failed startup");
    assert!(metrics.report("").jobs.is_empty(), "nothing is remembered for a report that is not there");
}

#[tokio::test]
async fn a_startup_load_that_cannot_list_the_reports_hands_the_failure_back() {
    let store = Arc::new(BatchObjects::default());
    *store.walk_error.lock().unwrap() = true;

    let metrics = BatchJobMetrics::default();
    let error = metrics.init(&Ctx::background(), &*store).await.expect_err("the reports cannot be listed");
    assert_eq!(error.to_string(), "the walk of the meta volume failed");
}

#[tokio::test]
async fn the_metrics_of_a_finished_job_are_forgotten_once_they_are_old() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let store = Arc::new(BatchObjects::default());
    let (job, mut info) = finished_job();
    info.update_after(&Ctx::background(), &*store, Duration::ZERO, &job).await.expect("the report of a finished run is written");

    let metrics = Arc::new(BatchJobMetrics::default());
    info.last_update = Timestamp::from_secs_nanos(1_000_000_000, 0);
    metrics.save(&job.id, &info);
    assert!(metrics.report(&job.id).jobs.contains_key(&job.id), "the metrics of a job are kept while it is recent");

    let ctx = Ctx::background();
    let cleaner = {
        let (metrics, ctx) = (metrics.clone(), ctx.clone());
        tokio::spawn(async move { metrics.purge_job_metrics(&ctx, &app.infra, Duration::from_millis(5)).await; })
    };
    tokio::time::sleep(Duration::from_millis(40)).await;
    ctx.cancel();
    cleaner.await.expect("the cleaner ends with its context");

    assert!(metrics.report("").jobs.is_empty(), "a finished job older than the retention is forgotten, and its report removed");
}

#[tokio::test]
async fn the_job_record_of_a_forgotten_job_is_removed_from_the_meta_volume() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let store = Arc::new(BatchObjects::default());
    app.infra.objects.svc_set(Some(store.clone()));

    let (job, mut info) = finished_job();
    info.update_after(&Ctx::background(), &*store, Duration::ZERO, &job).await.expect("the report of a finished run is written");

    let metrics = Arc::new(BatchJobMetrics::default());
    info.last_update = Timestamp::from_secs_nanos(1_000_000_000, 0);
    metrics.save(&job.id, &info);

    let ctx = Ctx::background();
    let cleaner = {
        let (metrics, ctx) = (metrics.clone(), ctx.clone());
        tokio::spawn(async move { metrics.purge_job_metrics(&ctx, &app.infra, Duration::from_millis(5)).await; })
    };
    tokio::time::sleep(Duration::from_millis(40)).await;
    ctx.cancel();
    cleaner.await.expect("the cleaner ends with its context");

    let deleted = store.deleted.lock().unwrap().clone();
    assert_eq!(deleted.len(), 1, "the forgotten job is removed once its metrics are");
    assert_eq!(deleted[0].0, store.sys_dirs().meta(), "the removal happens in the meta volume");
    assert!(deleted[0].1.ends_with("/job-1"), "the object removed is the job record of the forgotten job");
}

#[tokio::test]
async fn a_report_the_walk_cannot_name_ends_the_startup_load_with_that_failure() {
    let store = Arc::new(BatchObjects::default());
    *store.walk_item_error.lock().unwrap() = true;

    let metrics = BatchJobMetrics::default();
    let error = metrics.init(&Ctx::background(), &*store).await.expect_err("one key of the reports could not be listed");
    assert_eq!(error.to_string(), "a drive is down", "the failure of the listing is handed back as the reason the metrics did not load");
}

#[tokio::test]
async fn a_report_that_cannot_be_read_is_left_out_of_the_metrics_without_failing_the_load() {
    let store = Arc::new(BatchObjects::default());
    let (_, info) = finished_job();
    let path = info.get_job_report_path().expect("an expire job writes an expire report");
    *store.listed.lock().unwrap() = vec![ObjectInfo { name: path.clone(), ..Default::default() }];
    store.bad_reads.lock().unwrap().insert(path.clone());

    let metrics = BatchJobMetrics::default();
    metrics.init(&Ctx::background(), &*store).await.expect("a report that cannot be read is not a failed startup");
    assert!(metrics.report("").jobs.is_empty(), "nothing is remembered for a report the store would not open");
    assert_eq!(store.reads.lock().unwrap().as_slice(), [path], "the report was opened once before it was given up on");
}

#[tokio::test]
async fn the_cleaner_forgets_only_a_finished_job_whose_report_is_old() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let metrics = BatchJobMetrics::default();
    let long_ago = Timestamp::from_secs_nanos(1_000_000_000, 0);

    let mut done = record("done-long-ago", true);
    done.last_update = long_ago;
    let mut broken = record("failed-long-ago", false);
    broken.failed = true;
    broken.last_update = long_ago;
    let mut running = record("running-long-ago", false);
    running.last_update = long_ago;
    let recent = BatchJobInfo { last_update: Timestamp::now(), ..record("finished-recently", true) };
    for (id, info) in [("done-long-ago", &done), ("failed-long-ago", &broken), ("running-long-ago", &running), ("finished-recently", &recent)] {
        metrics.save(id, info);
    }

    metrics.purge_old_jobs(&Ctx::background(), &app.infra).await;

    let known = metrics.report("").jobs;
    assert!(known.contains_key("running-long-ago"), "a job that has not ended keeps its metrics however old its last report is");
    assert!(known.contains_key("finished-recently"), "a finished job keeps its metrics while its report is recent");
    assert!(!known.contains_key("done-long-ago") && !known.contains_key("failed-long-ago"), "a job that ended long ago is forgotten, whether it completed or failed");
}
