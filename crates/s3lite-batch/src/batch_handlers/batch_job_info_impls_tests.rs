//! The record a batch job keeps: its report path, its counters, its clone and the metric it reports.
#![warn(unused_must_use)]
use super::*;
use std::sync::Arc;
use s3lite_time::Timestamp;

fn record(kind: &str) -> BatchJobInfo {
    BatchJobInfo {
        job_id: "job-1".to_string(),
        job_type: kind.to_string(),
        start_time: Timestamp::from_secs_nanos(1_700_000_000, 0),
        last_update: Timestamp::from_secs_nanos(1_700_000_600, 0),
        retry_attempts: 2,
        complete: true,
        failed: true,
        bucket: "photos".to_string(),
        object: "a.jpg".to_string(),
        objects: 3,
        delete_markers: 1,
        objects_failed: 2,
        delete_markers_failed: 4,
        bytes_transferred: 30,
        bytes_failed: 40,
        ..Default::default()
    }
}

// The same record as a file in the meta volume: what a run persists and what the next one reads back.
use crate::batch_objects_tests::BatchObjects;
use crate::{BatchJobExpire, BatchJobSubmitter};

fn expire_request() -> BatchJobRequest {
    BatchJobRequest { id: "job-1".to_string(), expire: Some(BatchJobExpire::default()), ..Default::default() }
}

fn expire_record() -> BatchJobInfo {
    record(admin_types::BATCH_JOB_EXPIRE.0)
}

// The server debug switch is read once per process, so both of its values are exercised by running this test again as a child.
const DEBUG_CHILD: &str = "S3LITE_BATCH_DEBUG_UNIT_CHILD";
const DEBUG_TEST: &str = "batch_handlers::batch_job_info_impls::batch_job_info_impls_tests::the_server_debug_switch_traces_the_report_a_run_persists";

#[tokio::test]
async fn the_server_debug_switch_traces_the_report_a_run_persists() {
    if std::env::var_os(DEBUG_CHILD).is_some() {
        let ctx = Ctx::background();
        let store = BatchObjects::default();
        let mut info = expire_record();
        info.update_after(&ctx, &store, Duration::ZERO, &expire_request()).await.expect("the child persists its record");
        return;
    }

    for (mode, expected) in [("off", false), ("on", true)] {
        let output = std::process::Command::new(std::env::current_exe().expect("the test binary itself"))
            .args(["--exact", DEBUG_TEST, "--nocapture"])
            .env(DEBUG_CHILD, "1")
            .env("_S3LITE_SERVER_DEBUG", mode)
            .output()
            .expect("the child could not be run");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success() && stdout.contains("1 passed"), "debug {mode}: {stdout}\n{stderr}");
        assert_eq!(stderr.contains("persisting info on drive"), expected, "debug {mode}: {stderr}");
    }
}

#[path = "batch_job_info_impls_tests/counters_job_tests.rs"]
mod counters_job_tests;
#[path = "batch_job_info_impls_tests/job_server_tests.rs"]
mod job_server_tests;
