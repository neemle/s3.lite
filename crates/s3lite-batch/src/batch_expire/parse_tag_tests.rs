//! The tag string of a version, and the pair matching the expire filters use.
#![warn(unused_must_use)]
use super::*;

#[test]
fn an_empty_tag_string_is_an_empty_map_and_a_broken_one_is_no_map_at_all() {
    assert!(parse_tag_map("").unwrap().is_empty(), "a version without tags has an empty map");
    let map = parse_tag_map("name=pick1&class=secret").unwrap();
    assert_eq!(map.len(), 2);
    assert_eq!(map.get("name").map(String::as_str), Some("pick1"));
    assert!(parse_tag_map("name=pick1&=2").is_none(), "a tag without a key is not a tag set at all");
}

#[test]
fn every_filter_of_a_rule_has_to_find_one_of_the_pairs_of_the_version() {
    let filters = [BatchJobKV { key: "name".to_string(), value: "pick*".to_string(), ..Default::default() }];
    let pairs = [("name".to_string(), "pick1".to_string()), ("class".to_string(), "secret".to_string())];
    assert!(every_filter_matches(&filters, pairs.iter().map(|(key, value)| (key, value))));

    let without = [("class".to_string(), "secret".to_string())];
    assert!(!every_filter_matches(&filters, without.iter().map(|(key, value)| (key, value))), "a version that misses one filter of the rule is not matched");
}

#[test]
fn an_object_lock_refusal_is_seen_through_the_causes_of_an_error() {
    let locked = Error::new(crate::ObjectLocked::default()).context("purging the key");
    assert!(is_err_object_locked(&locked));
    assert!(!is_err_object_locked(&anyhow::anyhow!("the drive went away")));
    assert!(errors_is(&locked, &crate::ObjectLocked::default()));
    assert!(!errors_is(&locked, &"a different message"));
}use crate::batch_objects_tests::BatchObjects;
use crate::internal::auth;
use crate::pkg::policy;
use crate::tests::{TestBatchPolicies, TestIam, state_with_policies};
use crate::{AppState, AuthCtx, BatchJobExpire, BatchJobInfo, BatchJobRequest, UserIdentity, is_batch_job_unavailable, new_batch_job_submitter_with};
use s3lite_ctx::Ctx;
use std::sync::Arc;

fn account() -> auth::Credentials {
    auth::Credentials { access_key: "worker-key".to_string(), secret_key: "secret".to_string(), parent_user: "worker-key".to_string(), ..Default::default() }
}

fn state(policies: TestBatchPolicies) -> &'static AppState {
    state_with_policies(TestIam::holding("worker-key", UserIdentity { credentials: account(), ..Default::default() }), Arc::new(policies))
}

// An expire job that records the credential that submitted it: exactly one job type, one bucket.
fn submitted_expire_job(app: &'static AppState) -> BatchJobRequest {
    BatchJobRequest {
        id: "job-1".to_string(),
        expire: Some(BatchJobExpire { bucket: "photos".to_string(), ..Default::default() }),
        submitter: Some(Arc::new(new_batch_job_submitter_with(&AuthCtx::of(app), &account()).expect("a submitted job records its credential"))),
        ctx: Ctx::background(),
        ..Default::default()
    }
}

fn listings_allow() -> policy::Policy {
    policy::Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:ListBucket","s3:ListBucketVersions"],"Resource":["arn:aws:s3:::photos"]}]}"#).expect("a valid policy document")
}

fn running_info() -> BatchJobInfo {
    BatchJobInfo { job_id: "job-1".to_string(), job_type: "expire".to_string(), ..Default::default() }
}

#[tokio::test]
async fn a_job_whose_progress_cannot_be_read_waits_for_the_volume_instead_of_failing() {
    let app = state(TestBatchPolicies::default());
    let job = submitted_expire_job(app);
    let store = Arc::new(BatchObjects::default());
    let mut info = running_info();
    store.bad_reads.lock().unwrap().insert(job.get_job_report_path().expect("an expire job has a report path"));

    let error = batch_load_and_authorize(BatchJobInfoRef(&mut info), &Ctx::background(), &*store, &job, app).await.unwrap_err();
    assert!(is_batch_job_unavailable(&error), "the run is tried again later, the job is not ended: {error}");
    assert!(error.to_string().contains("loading job progress"), "the outage says what could not be read: {error}");
}

#[tokio::test]
async fn a_finished_job_is_never_run_again_nor_its_submitter_checked() {
    let policies = Arc::new(TestBatchPolicies::default());
    let app = state_with_policies(TestIam::holding("worker-key", UserIdentity { credentials: account(), ..Default::default() }), policies.clone());
    let job = submitted_expire_job(app);
    let store = Arc::new(BatchObjects::default());
    let mut info = BatchJobInfo { complete: true, ..running_info() };

    assert_eq!(batch_load_and_authorize(BatchJobInfoRef(&mut info), &Ctx::background(), &*store, &job, app).await.unwrap(), false, "a job that is complete has nothing left to run");
    assert!(policies.asked.read().is_empty(), "a credential that expired since the job finished cannot turn it into a failed job");
}

#[tokio::test]
async fn a_job_that_is_refused_at_its_start_has_nothing_to_run() {
    let app = state(TestBatchPolicies::default());
    let job = submitted_expire_job(app);
    let store = Arc::new(BatchObjects::default());
    let mut info = running_info();

    assert_eq!(batch_load_and_authorize(BatchJobInfoRef(&mut info), &Ctx::background(), &*store, &job, app).await.unwrap(), false, "the refusal of the submitter ends the job before its first listing");
    assert!(info.failed && info.refused(), "the job was written as failed, not left running");
}

#[tokio::test]
async fn a_job_whose_submitter_is_allowed_is_handed_to_the_run() {
    let app = state(TestBatchPolicies { mapped: Some(listings_allow()), ..Default::default() });
    let job = submitted_expire_job(app);
    let store = Arc::new(BatchObjects::default());
    let mut info = running_info();

    assert!(batch_load_and_authorize(BatchJobInfoRef(&mut info), &Ctx::background(), &*store, &job, app).await.expect("the submitter may walk this bucket"), "the run goes on with the job");
    assert!(!info.refused() && !info.complete);
}
