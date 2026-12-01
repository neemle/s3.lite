//! What the trace of a batch job says about one object it touched.
#![warn(unused_must_use)]
use super::*;
use crate::ObjectInfo;
use anyhow::anyhow;

fn trace_of(metric: BatchJobMetric, job: &str, attempts: i64) -> BatchJobTrace {
    BatchJobTrace { metric, job: job.to_string(), start_time: std::time::SystemTime::now(), attempts }
}

#[test]
fn a_retry_of_a_job_is_traced_with_the_attempt_that_is_running() {
    let object = ObjectInfo { name: "contracts/2024.pdf".to_string(), version_id: "v-7".to_string(), ..Default::default() };
    let info = trace_of(BATCH_JOB_METRIC_EXPIRE, "clean-logs", 2).info(Duration::from_millis(12), &object, None);
    assert_eq!(info.func_name, "Expire() (job-name=clean-logs,attempts=2nd)", "the attempt is counted as an ordinal");
    assert_eq!(info.path, "contracts/2024.pdf (versionID=v-7)", "a version is named by name and version id");
    assert_eq!(info.trace_type, admin_types::TRACE_BATCH_EXPIRE);
    assert!(info.error.is_empty(), "a version that was handled carries no error");
}

#[test]
fn the_first_attempt_of_a_job_is_traced_without_an_attempt_number() {
    let object = ObjectInfo { name: "plain.txt".to_string(), ..Default::default() };
    let info = trace_of(BATCH_JOB_METRIC_REPLICATION, "copy-archive", 0).info(Duration::from_millis(3), &object, None);
    assert_eq!(info.func_name, "Replication() (job-name=copy-archive)");
    assert_eq!(info.path, "plain.txt (versionID=)", "an unversioned object is traced with an empty version");
    assert_eq!(info.trace_type, admin_types::TRACE_BATCH_REPLICATION);
}

#[test]
fn each_kind_of_job_is_traced_under_its_own_kind() {
    let object = ObjectInfo { name: "a".to_string(), ..Default::default() };
    let kinds = [
        (BATCH_JOB_METRIC_REPLICATION, "Replication", admin_types::TRACE_BATCH_REPLICATION),
        (BATCH_JOB_METRIC_KEY_ROTATION, "KeyRotation", admin_types::TRACE_BATCH_KEY_ROTATION),
        (BATCH_JOB_METRIC_EXPIRE, "Expire", admin_types::TRACE_BATCH_EXPIRE),
    ];
    for (metric, name, trace_type) in kinds {
        let info = trace_of(metric, "job-1", 1).info(Duration::ZERO, &object, None);
        assert_eq!(info.func_name, format!("{name}() (job-name=job-1,attempts=1st)"));
        assert_eq!(info.trace_type, trace_type, "{name} is traced under its own kind");
    }
}

#[test]
fn a_metric_of_no_known_kind_is_still_traced_as_a_batch_job() {
    let object = ObjectInfo { name: "a".to_string(), ..Default::default() };
    let info = trace_of(BatchJobMetric(7), "job-1", 11).info(Duration::ZERO, &object, None);
    assert_eq!(info.func_name, "batchJobMetric(7)() (job-name=job-1,attempts=11th)", "an unknown metric is named by its number");
    assert_eq!(info.trace_type, admin_types::TRACE_BATCH_REPLICATION, "and it is reported under the batch kind a subscriber of any batch job reads");
}

#[test]
fn a_version_the_job_failed_on_carries_the_reason_into_the_trace() {
    let object = ObjectInfo { name: "sealed/x".to_string(), version_id: "v-1".to_string(), ..Default::default() };
    let info = trace_of(BATCH_JOB_METRIC_KEY_ROTATION, "rotate-sealed", 1).info(Duration::from_millis(1), &object, Some(&anyhow!("the version is locked")));
    assert_eq!(info.error, "the version is locked");
}

#[tokio::test]
async fn the_trace_of_an_object_reaches_the_one_listening_for_batch_jobs() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    *app.cells.rt.local_node_name.write() = "node-1:9000".to_string();

    let (sender, mut received) = tokio::sync::mpsc::channel(8);
    let done = tokio_util::sync::CancellationToken::new();
    app.tele.trace.subscribe(admin_types::TRACE_BATCH, sender, done.clone(), None).expect("a subscriber is added to the trace bus");
    assert_eq!(app.tele.trace.num_subscribers(admin_types::TRACE_BATCH), 1, "the bus counts the subscriber of any batch kind");

    let object = ObjectInfo { name: "logs/a.txt".to_string(), version_id: "v-2".to_string(), ..Default::default() };
    trace_of(BATCH_JOB_METRIC_EXPIRE, "clean-logs", 1).publish(app, &object, Some(&anyhow!("the version is locked")));

    let published = received.recv().await.expect("the subscriber is handed the trace of the object");
    assert_eq!(published.func_name, "Expire() (job-name=clean-logs,attempts=1st)");
    assert_eq!(published.trace_type, admin_types::TRACE_BATCH_EXPIRE, "the trace arrives under the kind of its own job");
    assert_eq!(published.path, "logs/a.txt (versionID=v-2)");
    assert_eq!(published.error, "the version is locked", "the reason the object failed travels with the trace");
    assert_eq!(published.node_name, "node-1:9000", "the trace names the node that ran the job");

    done.cancel();
}
