//! Whether a batch job may start: its submitter is resolved and allowed again, and the outcome is written back.
#![warn(unused_must_use)]

use super::*;
use crate::batch_authz::constants::{BATCH_JOB_SUBMITTER_VERSION, BATCH_SUBMITTER_USER, ERR_BATCH_JOB_RESUBMIT};
use crate::batch_objects_tests::BatchObjects;
use crate::internal::auth;
use crate::pkg::policy;
use crate::tests::{TestBatchPolicies, TestIam, state_with_policies};
use crate::{BATCH_AUTHORIZED_REPORT_VERSION, BATCH_EXPIRE_VERSION, BatchJobExpire, BatchJobKeyRotateV1, BatchJobSubmitter, UserIdentity, new_batch_job_submitter_with};
use anyhow::anyhow;
use s3lite_ctx::Ctx;
use std::sync::Arc;

const ROOT_KEY: &str = "root-account";
const ROOT_SECRET: &str = "root-secret";

fn account() -> auth::Credentials {
    auth::Credentials { access_key: "worker-key".to_string(), secret_key: "secret".to_string(), parent_user: "worker-key".to_string(), ..Default::default() }
}

fn root() -> auth::Credentials {
    auth::Credentials { access_key: ROOT_KEY.to_string(), secret_key: ROOT_SECRET.to_string(), parent_user: ROOT_KEY.to_string(), ..Default::default() }
}

// A process state whose IAM holds one account, answers for the batch policy port, and has the root credential of the account.
fn state(policies: TestBatchPolicies) -> &'static AppState {
    let app = state_with_policies(TestIam::holding("worker-key", UserIdentity { credentials: account(), ..Default::default() }), Arc::new(policies));
    let mut cred = app.iam.active_cred.write();
    cred.access_key = ROOT_KEY.to_string();
    cred.secret_key = ROOT_SECRET.to_string();
    app
}

fn policy_of(document: &str) -> policy::Policy {
    policy::Policy::unmarshal_json(document.as_bytes()).expect("a valid policy document")
}

// The listings an expire job has to be allowed before it walks a single object.
fn listings_allow() -> policy::Policy {
    policy_of(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:ListBucket","s3:ListBucketVersions"],"Resource":["arn:aws:s3:::photos"]}]}"#)
}

// An expire job over one bucket: exactly one job type, as the pool requires.
fn expire_job() -> BatchJobRequest {
    BatchJobRequest { id: "job-1".to_string(), expire: Some(BatchJobExpire { bucket: "photos".to_string(), ..Default::default() }), ctx: Ctx::background(), ..Default::default() }
}

fn submitted_by(job: &mut BatchJobRequest, app: &'static AppState, cred: &auth::Credentials) {
    job.submitter = Some(Arc::new(new_batch_job_submitter_with(&AuthCtx::of(app), cred).expect("a submitted job records the credential that submitted it")));
}

// The record a job keeps while it runs, for the kind of job the tests start.
fn record() -> BatchJobInfo {
    BatchJobInfo { job_id: "job-1".to_string(), job_type: "expire".to_string(), ..Default::default() }
}

fn saved(store: &BatchObjects, info: &BatchJobInfo) -> Vec<u8> {
    let path = info.get_job_report_path().expect("an expire job writes an expire report");
    store.documents.lock().unwrap().get(&path).cloned().unwrap_or_default()
}

#[test]
fn a_refused_job_keeps_the_first_reason_it_was_refused_for() {
    let mut info = record();
    assert!(!info.refused(), "a job that was never refused is not refused");

    info.refuse(&anyhow!("the credential that submitted the job is gone").into());
    info.refuse(&anyhow!("a later worker error").into());

    assert_eq!(info.failure_reason, "the credential that submitted the job is gone", "the reason the job really failed is never overwritten");
    assert!(info.failed && !info.complete, "a refused job is finished and failed");
    assert!(info.paused_reason.is_empty(), "a refusal is not a pause waiting for a retry");
    assert!(info.refused());
}

#[tokio::test]
async fn a_job_the_submitter_is_not_allowed_starts_never_and_is_written_as_failed() {
    let app = state(TestBatchPolicies { mapped: Some(policy_of(r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#)), ..Default::default() });
    let mut job = expire_job();
    submitted_by(&mut job, app, &account());
    let store = Arc::new(BatchObjects::default());
    let mut info = record();

    let (done, error) = info.start_authorized(app, &Ctx::background(), &*store, &job).await;
    assert!(done, "the job is over before its first listing");
    assert!(error.is_none(), "a refusal is a decision, not a failure to be retried: {error:?}");
    assert_eq!(info.failure_reason, "the batch job submitter is not allowed s3:ListBucket on photos", "the first listing the job needs is the one it is refused for");
    assert!(info.failed && info.paused_reason.is_empty(), "a refused job is failed, not paused for a retry");
    assert!(!saved(&store, &info).is_empty(), "the refusal is written back, so the job is never started again");
}

#[tokio::test]
async fn a_definition_that_does_not_name_exactly_one_job_type_is_refused() {
    let app = state(TestBatchPolicies::default());
    let mut job = BatchJobRequest { key_rotate: Some(BatchJobKeyRotateV1 { bucket: "photos".to_string(), ..Default::default() }), ..expire_job() };
    submitted_by(&mut job, app, &root());
    let store = Arc::new(BatchObjects::default());
    let mut info = record();

    let (done, error) = info.start_authorized(app, &Ctx::background(), &*store, &job).await;
    assert!(done && error.is_none());
    assert_eq!(info.failure_reason, (*ERR_BATCH_JOB_SECTIONS).to_string(), "the root account is allowed everything, so only the definition itself can refuse this job");
}

#[tokio::test]
async fn a_job_that_records_no_submitter_is_refused_before_it_starts() {
    let app = state(TestBatchPolicies { mapped: Some(listings_allow()), ..Default::default() });
    let job = expire_job();
    let store = Arc::new(BatchObjects::default());
    let mut info = record();

    let (done, error) = info.start_authorized(app, &Ctx::background(), &*store, &job).await;
    assert!(done && error.is_none());
    assert_eq!(info.failure_reason, (*ERR_BATCH_JOB_RESUBMIT).to_string(), "a job queued by an earlier release is never authorized, whoever submitted it");
    assert_eq!(u16::from_le_bytes([saved(&store, &info)[2], saved(&store, &info)[3]]), BATCH_EXPIRE_VERSION, "a job that was never authorized keeps the report version of the older binaries");
}

#[tokio::test]
async fn an_identity_store_that_cannot_answer_pauses_the_job_for_a_later_start() {
    let app = state_with_policies(TestIam::unreachable(), Arc::new(TestBatchPolicies::default()));
    let mut job = expire_job();
    job.submitter = Some(Arc::new(BatchJobSubmitter { version: BATCH_JOB_SUBMITTER_VERSION, type_: BATCH_SUBMITTER_USER.to_string(), access_key: "worker-key".to_string(), parent_user: "worker-key".to_string(), ..Default::default() }));
    let store = Arc::new(BatchObjects::default());
    let mut info = record();

    let (done, error) = info.start_authorized(app, &Ctx::background(), &*store, &job).await;
    assert!(done, "nothing is decided while the identity store cannot answer");
    let error = error.expect("an outage is handed back to the caller that queued the job");
    assert!(is_batch_job_unavailable(&error), "the job waits for a later start instead of failing: {error}");
    assert_eq!(info.paused_reason, error.to_string(), "the job records why it is waiting, and is not failed");
    assert!(!info.failed && !info.complete);
    assert!(!saved(&store, &info).is_empty(), "the paused state is written back under a context that the outage does not cancel");
}

#[tokio::test]
async fn an_allowed_submitter_lets_the_job_start_and_clears_its_pause() {
    let app = state(TestBatchPolicies { mapped: Some(listings_allow()), ..Default::default() });
    let mut job = expire_job();
    submitted_by(&mut job, app, &account());
    let store = Arc::new(BatchObjects::default());
    let mut info = BatchJobInfo { paused_reason: "the meta volume was not reachable".to_string(), ..record() };

    let (done, error) = info.start_authorized(app, &Ctx::background(), &*store, &job).await;
    assert!(!done, "the job goes on to run");
    assert!(error.is_none(), "{error:?}");
    assert!(info.paused_reason.is_empty(), "the wait that paused the job is over once its submitter is allowed again");
    assert_eq!(u16::from_le_bytes([saved(&store, &info)[2], saved(&store, &info)[3]]), BATCH_AUTHORIZED_REPORT_VERSION, "an authorization-bearing report is written under the version older binaries cannot resume");
}

#[tokio::test]
async fn a_job_refused_at_an_earlier_start_is_never_evaluated_again() {
    let policies = Arc::new(TestBatchPolicies { mapped: Some(listings_allow()), ..Default::default() });
    let app = state_with_policies(TestIam::holding("worker-key", UserIdentity { credentials: account(), ..Default::default() }), policies.clone());
    let mut job = expire_job();
    submitted_by(&mut job, app, &account());
    let store = Arc::new(BatchObjects::default());
    let mut info = BatchJobInfo { failure_reason: "the batch job submitter is not allowed s3:ListBucket on photos".to_string(), failed: true, ..record() };

    let (done, error) = info.start_authorized(app, &Ctx::background(), &*store, &job).await;
    assert!(done && error.is_none());
    assert!(policies.asked.read().is_empty(), "a job that is already refused is not decided a second time");
    assert_eq!(info.failure_reason, "the batch job submitter is not allowed s3:ListBucket on photos", "the refusal of the earlier start is what the submitter reads");
}

#[tokio::test]
async fn a_refusal_that_cannot_be_written_leaves_the_job_to_a_later_start() {
    let app = state(TestBatchPolicies::default());
    let mut job = expire_job();
    submitted_by(&mut job, app, &account());
    let store = Arc::new(BatchObjects::default());
    let mut info = record();
    store.bad_writes.lock().unwrap().insert(info.get_job_report_path().expect("an expire job writes an expire report"));

    let (done, error) = info.start_authorized(app, &Ctx::background(), &*store, &job).await;
    assert!(done, "the job is refused either way");
    let error = error.expect("a refusal that never reached the meta volume is handed back");
    assert!(is_batch_job_unavailable(&error), "the caller has to try this start again: {error}");
    assert!(error.to_string().contains("saving job refusal"), "the outage says which write failed: {error}");
    assert!(info.refused(), "the job is refused in memory even though the write failed");
}

#[tokio::test]
async fn an_allowed_job_whose_record_cannot_be_written_is_an_outage() {
    let app = state(TestBatchPolicies { mapped: Some(listings_allow()), ..Default::default() });
    let mut job = expire_job();
    submitted_by(&mut job, app, &account());
    let store = Arc::new(BatchObjects::default());
    let mut info = record();
    store.bad_writes.lock().unwrap().insert(info.get_job_report_path().expect("an expire job writes an expire report"));

    let (done, error) = info.start_authorized(app, &Ctx::background(), &*store, &job).await;
    assert!(done, "a job whose authorized state was not saved does not run");
    let error = error.expect("the report of the authorization is what could not be written");
    assert!(error.to_string().contains("saving job progress"), "{error}");
    assert!(info.paused_reason.is_empty(), "the submitter was allowed: the job waits for the volume, it is not paused for a refusal");
}
