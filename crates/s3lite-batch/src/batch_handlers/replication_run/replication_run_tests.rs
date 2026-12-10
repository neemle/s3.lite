//! One run of a replication job: the attempts that copy its objects, and the progress they report.
#![warn(unused_must_use)]

use super::*;
use crate::batch_handlers::replication_run::owned_progress::new_progress;
use crate::batch_handlers::constants::{BATCH_REPL_JOB_API_VERSION, BATCH_REPL_JOB_DEFAULT_RETRIES, BATCH_REPL_JOB_DEFAULT_RETRY_DELAY};
use crate::{batch_job_replicate_resource_remote, BATCH_JOB_REPLICATE_RESOURCE_S3, BatchJobKV, BatchJobNotification, BatchJobPrefix, BatchJobRetry};
use crate::batch_objects_tests::BatchObjects;
use crate::internal::auth;
use crate::internal::bucket::replication::VersionPurgeStatusType;
use crate::pkg::policy;
use crate::tests::{Asked, Remote, Reply, TestBatchPolicies, TestIam, state_with_policies};
use crate::{AuthCtx, BatchJobInfo, BatchJobReplicateCredentials, BatchJobReplicateSource, BatchJobReplicateTarget, UserIdentity, NULL_VERSION_ID, new_batch_job_submitter_with};
use anyhow::anyhow;
use s3lite_service_core::cmd::BucketVersioningQueries;
use s3lite_time::Timestamp;
use s3lite_types::cmd::ObjectPartInfo;
use std::sync::Arc;
use std::time::Duration;

// ---------------------------------------------------------------------------
// What a denied or partial listing costs, and which version an action is authorized for.
// ---------------------------------------------------------------------------

use crate::internal::crypto;

#[tokio::test(flavor = "multi_thread")]
async fn a_run_of_a_server_configured_with_a_broken_worker_count_never_starts_an_attempt() {
    if std::env::var_os(BROKEN_WORKERS_CHILD).is_some() {
        let h = push_run(Vec::new(), &[("a.txt", "hello")]);
        let error = h.run.clone().run(&Ctx::background()).await.expect_err("the server cannot build the workers of the attempt");
        assert_eq!(error.to_string(), "invalid digit found in string", "the server says the configured worker count is not a number: {error}");
        assert!(h.far.requests().is_empty(), "an attempt that could not start copied nothing");
        return;
    }

    let output = std::process::Command::new(std::env::current_exe().expect("the test binary itself"))
        .args(["--exact", BROKEN_WORKERS_TEST, "--nocapture"])
        .env(BROKEN_WORKERS_CHILD, "1")
        .env(crate::batch_handlers::replication_run::constants::WORKERS_ENV, "many")
        .output()
        .expect("the child could not be run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(output.status.success() && stdout.contains("1 passed"), "the child should have seen the unusable worker count: {stdout}\n{stderr}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_of_a_server_configured_without_replication_workers_never_starts_an_attempt() {
    if std::env::var_os(NO_WORKERS_CHILD).is_some() {
        let h = push_run(Vec::new(), &[("a.txt", "hello")]);
        let error = h.run.clone().run(&Ctx::background()).await.expect_err("the server cannot build a pool of no workers");
        assert_eq!(error.to_string(), "n must be > 0", "the server says what it refused about the configured count: {error}");
        assert!(h.far.requests().is_empty(), "an attempt that could not start copied nothing");
        assert!(!h.run.progress.read().complete, "a run that never started an attempt did not complete");
        return;
    }

    let output = std::process::Command::new(std::env::current_exe().expect("the test binary itself"))
        .args(["--exact", NO_WORKERS_TEST, "--nocapture"])
        .env(NO_WORKERS_CHILD, "1")
        .env(crate::batch_handlers::replication_run::constants::WORKERS_ENV, "0")
        .output()
        .expect("the child could not be run");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    assert!(output.status.success() && stdout.contains("1 passed"), "the child should have seen the refused worker count: {stdout}\n{stderr}");
}

#[path = "replication_run_tests/push_attempt_tests.rs"]
mod push_attempt_tests;
#[path = "replication_run_tests/pull_listed_tests.rs"]
mod pull_listed_tests;
#[path = "replication_run_tests/source_object_tests.rs"]
mod source_object_tests;
#[path = "replication_run_tests/version_target_tests.rs"]
mod version_target_tests;
#[path = "replication_run_tests/job_target_tests.rs"]
mod job_target_tests;
#[path = "replication_run_tests/source_job_tests.rs"]
mod source_job_tests;
#[path = "replication_run_tests/target_will_tests.rs"]
mod target_will_tests;

use push_attempt_tests::{
    Harness,
    Versioning,
    account,
    allow_push_reads,
    allow_push_reads_with_retention,
    push_definition,
    push_run,
    push_run_def,
    push_run_def_store,
    push_run_over,
    stored,
    version,
};
use pull_listed_tests::{
    ObjectLock,
    allow_pull_writes,
    listed_marker,
    listed_plain,
    listed_version,
    object_body,
    plain_listing,
    pull_definition,
    pull_run,
    pull_run_with,
    pulled,
    puts_of,
    reads_of,
    stat_reply,
    versions_listing,
};
use source_object_tests::{BROKEN_WORKERS_CHILD, BROKEN_WORKERS_TEST};
use version_target_tests::{
    allow_push_start,
    asked_of,
    begun,
    header_of,
    marker,
    NO_WORKERS_CHILD,
    NO_WORKERS_TEST,
    purged,
    s3_target_definition,
    stored_multipart,
};
