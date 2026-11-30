//! The in-memory status of the batch jobs the server knows about.
#![warn(unused_must_use)]
use super::*;
use crate::BATCH_JOB_METRIC_EXPIRE;
use anyhow::anyhow;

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