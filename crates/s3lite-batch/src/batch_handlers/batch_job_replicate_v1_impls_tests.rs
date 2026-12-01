//! What a replication job definition accepts before it runs, what a push asks permission for, and what the job reports
//! to the notification endpoint it was given.
#![warn(unused_must_use)]

use super::*;
use crate::batch_handlers::constants::BATCH_REPL_JOB_API_VERSION;
use crate::internal::auth;
use crate::tests::{TestBatchPolicies, TestIam, state_with_policies};
use crate::{BatchActor, UserIdentity, is_batch_job_authz_error, new_batch_job_submitter_with};
use crate::batch_objects_tests::BatchObjects;
use crate::tests::{Remote, Reply};
use crate::{
    AppState, BatchJobInfo, BatchJobKV, BatchJobReplicateCredentials, BatchJobReplicateResourceType,
    BatchJobReplicateSource, BatchJobReplicateTarget, BatchJobRequest, BatchJobSnowball,
    BATCH_JOB_REPLICATE_RESOURCE_S3,
};
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::sync::Arc;

// The snowball options a submitted job carries: the admin API fills them before the job is validated.
fn snowball() -> BatchJobSnowball {
    BatchJobSnowball { disable: Some(false), batch: Some(100), in_memory: Some(true), compress: Some(false), smaller_than: Some("5MiB".to_string()), skip_errs: Some(true), ..Default::default() }
}

fn creds(access_key: &str) -> BatchJobReplicateCredentials {
    BatchJobReplicateCredentials { access_key: access_key.to_string(), secret_key: "secret-of-the-far-end".to_string(), ..Default::default() }
}

// A push: a bucket of this cluster to a remote target. Both sides are s3.lite clusters.
fn push_job() -> BatchJobReplicateV1 {
    BatchJobReplicateV1 {
        api_version: BATCH_REPL_JOB_API_VERSION.to_string(),
        source: BatchJobReplicateSource { type_: BATCH_JOB_REPLICATE_RESOURCE_REMOTE.clone(), bucket: "photos".to_string(), snowball: snowball(), ..Default::default() },
        target: BatchJobReplicateTarget { type_: BATCH_JOB_REPLICATE_RESOURCE_REMOTE.clone(), bucket: "archive".to_string(), endpoint: "http://target.example.com".to_string(), creds: creds("AKIATARGETKEY"), ..Default::default() },
        ..Default::default()
    }
}

// The far end, saying that its bucket is versioned.
fn far_end() -> Arc<Remote> {
    let far = Remote::new();
    far.answer("GET", "versioning", Reply::xml("<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>"));
    far
}

// The far end, saying that its bucket keeps no versions.
fn far_end_unversioned() -> Arc<Remote> {
    let far = Remote::new();
    far.answer("GET", "versioning", Reply::xml("<VersioningConfiguration></VersioningConfiguration>"));
    far
}

// The drives of this cluster: both buckets of the job are there, so a refusal is about the job and not about a bucket.
fn store() -> Arc<BatchObjects> {
    let api = BatchObjects::default();
    api.buckets.lock().unwrap().extend(["photos".to_string(), "archive".to_string()]);
    Arc::new(api)
}

async fn refused(job: &mut BatchJobReplicateV1) -> anyhow::Error {
    let app = AppState::new();
    let far = far_end();
    app.repl.set_instance_transport(far);
    let request = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };
    job.ensure_valid(&app.repl, &Ctx::background(), &request, &*store()).await.err().expect("the job definition is refused")
}

#[tokio::test]
async fn only_v1_of_a_replication_job_is_understood() {
    let mut job = push_job();
    job.api_version = "v2".to_string();
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "an unknown apiVersion is a bad request: {error}");
}

#[tokio::test]
async fn a_job_has_exactly_one_remote_end() {
    let mut job = push_job();
    job.source.endpoint = "http://source.example.com".to_string();
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a job copying between two remote ends is not a batch replication job: {error}");
}

#[tokio::test]
async fn a_job_without_credentials_cannot_sign_for_its_remote_end() {
    let mut job = push_job();
    job.target.creds = BatchJobReplicateCredentials::default();
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "no side of the job holds a key to sign with: {error}");
}

#[tokio::test]
async fn a_job_must_name_both_of_its_buckets() {
    let mut job = push_job();
    job.target.bucket = String::new();
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a job that does not say where it copies to copies nothing: {error}");
}

#[tokio::test]
async fn a_valid_job_keeps_a_client_for_its_remote_end() {
    let app = AppState::new();
    let far = far_end();
    app.repl.set_instance_transport(far.clone());
    let mut job = push_job();
    let request = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };

    job.ensure_valid(&app.repl, &Ctx::background(), &request, &*store()).await.expect("a job naming two existing buckets is accepted");
    assert!(job.clnt.is_some(), "the validated job keeps the client its run copies with");
    let asked = far.requests();
    assert_eq!(asked.len(), 2, "the local bucket is read from the drives and the remote one over the transport: {asked:?}");
    assert!(asked[1].uri.contains("archive"), "the far end is asked about the bucket of the job: {}", asked[1].uri);
}

#[tokio::test]
async fn a_local_bucket_that_is_not_there_is_reported_as_a_missing_source() {
    let app = AppState::new();
    let far = far_end();
    app.repl.set_instance_transport(far.clone());
    let mut job = push_job();
    let request = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };

    let absent = BatchObjects::default();
    let error = job.ensure_valid(&app.repl, &Ctx::background(), &request, &absent).await.err().expect("the source bucket of the job does not exist");
    let problem = error.downcast_ref::<BatchReplicationJobError>().expect("a batch job error naming the code the submitter sees");
    assert_eq!(problem.code, "NoSuchSourceBucket");
    assert!(far.requests().is_empty(), "the far end is not asked anything once the local bucket is known to be missing");
}

#[tokio::test]
async fn a_remote_bucket_that_is_not_there_is_reported_as_a_missing_target() {
    let app = AppState::new();
    let far = Remote::new();
    far.answer("GET", "versioning", Reply::error(http::StatusCode::NOT_FOUND, "NoSuchBucket", "the bucket is not there"));
    app.repl.set_instance_transport(far.clone());
    let mut job = push_job();
    let request = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };

    let error = job.ensure_valid(&app.repl, &Ctx::background(), &request, &*store()).await.err().expect("the target bucket of the job does not exist");
    let problem = error.downcast_ref::<BatchReplicationJobError>().expect("a batch job error naming the code the submitter sees");
    assert_eq!(problem.code, "NoSuchTargetBucket");
    assert_eq!(problem.http_status_code, 404);
}

#[tokio::test]
async fn a_versioned_source_does_not_copy_into_a_cluster_that_does_not_keep_versions() {
    let app = AppState::new();
    let far = far_end_unversioned();
    app.repl.set_instance_transport(far);
    let mut job = push_job();
    let api = store();
    *api.local_versioning.lock().unwrap() = true;
    let request = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };

    let error = job.ensure_valid(&app.repl, &Ctx::background(), &request, &*api).await.err().expect("the far end keeps no versions of what the source has");
    let problem = error.downcast_ref::<BatchReplicationJobError>().expect("a batch job error naming the code the submitter sees");
    assert_eq!(problem.code, "InvalidBucketState", "the source is versioned, the target must be too: {:?}", problem.description);
}

#[tokio::test]
async fn a_bucket_that_is_not_a_cluster_is_not_held_to_the_versioning_rule() {
    let app = AppState::new();
    let far = far_end();
    app.repl.set_instance_transport(far);
    let mut job = push_job();
    job.target.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    let api = store();
    *api.local_versioning.lock().unwrap() = true;
    let request = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };

    job.ensure_valid(&app.repl, &Ctx::background(), &request, &*api).await.expect("an S3 target is not asked whether it keeps versions of a versioned source");
}

#[tokio::test]
async fn credentials_come_with_the_endpoint_of_the_side_they_are_for() {
    let mut job = push_job();
    job.target.endpoint = String::new();
    job.source.endpoint = "http://source.example.com".to_string();
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a key for a side the job reaches locally signs nothing: {error}");
}

#[tokio::test]
async fn a_lookup_style_the_job_does_not_understand_is_refused() {
    let mut job = push_job();
    job.target.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    job.target.path = "sideways".to_string();
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "only on, off, auto or no path style is understood: {error}");
}

#[tokio::test]
async fn a_resource_type_that_is_not_known_is_refused() {
    let mut job = push_job();
    job.source.type_ = BatchJobReplicateResourceType("ftp".to_string().into());
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a job may copy from a cluster or from S3, not from anything else: {error}");
}

#[tokio::test]
async fn a_snowball_archive_of_zero_objects_is_refused() {
    let mut job = push_job();
    job.source.snowball.batch = Some(0);
    let error = refused(&mut job).await;
    assert!(error.to_string().contains("batch number"), "the job says which snowball setting is wrong: {error}");
}

#[tokio::test]
async fn a_snowball_size_that_is_not_a_size_is_refused() {
    let mut job = push_job();
    job.source.snowball.smaller_than = Some("ten bananas".to_string());
    let error = refused(&mut job).await;
    assert!(error.to_string().contains("ten bananas"), "the job says which size it could not read: {error}");
}

#[tokio::test]
async fn a_filter_entry_without_a_key_is_refused() {
    let mut job = push_job();
    job.flags.filter.metadata.push(BatchJobKV { key: String::new(), value: "jpeg".to_string(), ..Default::default() });
    let error = refused(&mut job).await;
    assert!(error.to_string().contains("key can't be empty"), "the filter entry without a key is named: {error}");
}

#[tokio::test]
async fn a_negative_retry_count_is_refused() {
    let mut job = push_job();
    job.flags.retry.attempts = -1;
    let error = refused(&mut job).await;
    assert!(error.to_string().contains("Invalid arguments"), "the retry block of the job is named: {error}");
}

#[tokio::test]
async fn a_negative_retry_delay_is_refused() {
    let mut job = push_job();
    job.flags.retry.delay = -1;
    let error = refused(&mut job).await;
    assert!(error.to_string().contains("Invalid arguments"), "the retry block of the job is named: {error}");
}

fn metadata(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(key, value)| (key.to_string(), value.to_string())).collect()
}

#[test]
fn a_push_asks_permission_for_every_read_of_the_version_it_copies() {
    let job = push_job();
    let object = ObjectInfo { name: "2024/a.jpg".to_string(), version_id: "v-one".to_string(), user_tags: "shot=studio".to_string(), user_defined: metadata(&[(xhttp::AMZ_OBJECT_LOCK_MODE, "GOVERNANCE"), (xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD, "ON")]), ..Default::default() };

    let requests = job.push_authz_requests(&object);
    let actions: Vec<String> = requests.iter().map(|request| request.action.to_string()).collect();
    assert_eq!(actions, vec!["s3:GetObject", "s3:GetObjectVersion", "s3:GetObjectTagging", "s3:GetObjectVersionTagging", "s3:GetObjectRetention", "s3:GetObjectLegalHold"], "the version, its tags, its retention and its legal hold are each read on their own");
    assert!(requests.iter().all(|request| request.bucket == "photos" && request.object == "2024/a.jpg" && request.version_id == "v-one" && request.tags == "shot=studio"), "every read is addressed to the exact version the push copies");
}

#[test]
fn a_push_of_a_plain_object_needs_only_the_two_reads() {
    let job = push_job();
    let object = ObjectInfo { name: "b.jpg".to_string(), ..Default::default() };

    let requests = job.push_authz_requests(&object);
    let actions: Vec<String> = requests.iter().map(|request| request.action.to_string()).collect();
    assert_eq!(actions, vec!["s3:GetObject", "s3:GetObjectVersion"], "with no tags and no lock metadata there is nothing else to read");
    assert_eq!(requests[0].version_id, NULL_VERSION_ID, "an object without a version id is addressed as the null version");
}

#[test]
fn a_retention_date_alone_makes_the_push_ask_for_the_retention() {
    let job = push_job();
    let object = ObjectInfo { name: "c.jpg".to_string(), version_id: "v-two".to_string(), user_defined: metadata(&[(xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, "2030-01-01T00:00:00.000Z")]), ..Default::default() };

    let actions: Vec<String> = job.push_authz_requests(&object).iter().map(|request| request.action.to_string()).collect();
    assert_eq!(actions, vec!["s3:GetObject", "s3:GetObjectVersion", "s3:GetObjectRetention"], "a version under retention is read for its retention, and a legal hold is not asked for");
}

#[tokio::test]
async fn a_job_that_ends_reports_to_the_endpoint_it_was_given() {
    let app = AppState::new();
    let far = Remote::new();
    far.answer("POST", "hook.example.com", Reply::ok());
    app.repl.set_instance_transport(far.clone());

    let mut job = push_job();
    job.flags.notify.endpoint = "https://hook.example.com/batch".to_string();
    job.flags.notify.token = "Bearer notify-token".to_string();
    let info = BatchJobInfo { job_id: "job-7".to_string(), job_type: "replicate".to_string(), complete: true, ..Default::default() };

    job.notify(&app.repl, &Ctx::background(), &info).await.expect("the notification was accepted");
    let asked = far.requests();
    assert_eq!(asked.len(), 1, "one report per end of the job: {asked:?}");
    assert_eq!(asked[0].method, "POST");
    assert_eq!(asked[0].uri, "https://hook.example.com/batch");
    assert_eq!(asked[0].authorization, "Bearer notify-token", "the token of the job is sent as the Authorization header");
    let body = String::from_utf8(asked[0].body.clone()).expect("the job record is sent as JSON");
    assert!(body.contains("job-7"), "the report names the job it is about: {body}");
}

#[tokio::test]
async fn a_notification_endpoint_that_refuses_the_report_is_an_error_of_the_job() {
    let app = AppState::new();
    let far = Remote::new();
    far.answer("POST", "hook.example.com", Reply::error(http::StatusCode::SERVICE_UNAVAILABLE, "SlowDown", "no room here"));
    app.repl.set_instance_transport(far);

    let mut job = push_job();
    job.flags.notify.endpoint = "https://hook.example.com/batch".to_string();
    let info = BatchJobInfo { job_id: "job-7".to_string(), ..Default::default() };

    let error = job.notify(&app.repl, &Ctx::background(), &info).await.err().expect("only a 200 counts as delivered");
    assert_eq!(error.to_string(), "503 Service Unavailable", "the report says what the endpoint answered");
}

#[tokio::test]
async fn a_job_without_a_notification_endpoint_reports_to_nobody() {
    let app = AppState::new();
    let far = Remote::new();
    app.repl.set_instance_transport(far.clone());

    let job = push_job();
    job.notify(&app.repl, &Ctx::background(), &BatchJobInfo { job_id: "job-7".to_string(), ..Default::default() }).await.expect("a job with no endpoint has nothing to report");
    assert!(far.requests().is_empty(), "nothing is sent when the job names no endpoint");
}

// A pull: the source is a bucket of a remote cluster, the target is a bucket of this one.
fn pull_job() -> BatchJobReplicateV1 {
    BatchJobReplicateV1 {
        api_version: BATCH_REPL_JOB_API_VERSION.to_string(),
        source: BatchJobReplicateSource { type_: BATCH_JOB_REPLICATE_RESOURCE_REMOTE.clone(), bucket: "photos".to_string(), endpoint: "http://source.example.com".to_string(), path: "on".to_string(), creds: creds("AKSOURCEKEY"), snowball: snowball(), ..Default::default() },
        target: BatchJobReplicateTarget { type_: BATCH_JOB_REPLICATE_RESOURCE_REMOTE.clone(), bucket: "archive".to_string(), ..Default::default() },
        ..Default::default()
    }
}

#[tokio::test]
async fn a_pull_job_keeps_a_client_for_its_remote_source() {
    let app = AppState::new();
    let far = far_end();
    app.repl.set_instance_transport(far.clone());
    let mut job = pull_job();
    let api = store();
    *api.local_versioning.lock().unwrap() = true;
    let request = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };

    job.ensure_valid(&app.repl, &Ctx::background(), &request, &*api).await.expect("a pull naming an existing local bucket is accepted");
    assert!(job.clnt.is_some(), "the validated job keeps the client its run reads the source with");
    let asked = far.requests();
    assert_eq!(asked.len(), 2, "the local target is read from the drives and only the remote source over the transport: {asked:?}");
    assert!(asked[1].uri.contains("photos"), "the far end is asked about the source bucket of the job: {}", asked[1].uri);
    assert!(!asked[1].uri.contains("archive"), "the bucket this cluster holds is never asked of the far end: {}", asked[1].uri);
}

#[tokio::test]
async fn a_pull_into_a_cluster_that_keeps_no_versions_is_refused() {
    let app = AppState::new();
    let far = far_end();
    app.repl.set_instance_transport(far);
    let mut job = pull_job();
    let request = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };

    let error = job.ensure_valid(&app.repl, &Ctx::background(), &request, &*store()).await.err().expect("this cluster keeps no versions of what the source holds");
    let problem = error.downcast_ref::<BatchReplicationJobError>().expect("a batch job error naming the code the submitter sees");
    assert_eq!(problem.code, "InvalidBucketState", "a versioned source may not be pulled where no version is kept: {:?}", problem.description);
    assert!(problem.description.contains("photos") && problem.description.contains("archive"), "the description names both buckets: {:?}", problem.description);
}

#[tokio::test]
async fn a_source_key_too_short_to_sign_with_is_refused() {
    let mut job = pull_job();
    job.source.creds.access_key = "ab".to_string();
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "the key of the remote source is checked like any other credential: {error}");
}

#[tokio::test]
async fn a_target_secret_too_short_to_sign_with_is_refused() {
    let mut job = push_job();
    job.target.creds.secret_key = "abc".to_string();
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a secret below the minimum length is no credential at all: {error}");
}

#[tokio::test]
async fn a_push_job_cannot_hand_credentials_for_its_local_source() {
    let mut job = push_job();
    job.source.creds = creds("AKSOURCEKEY");
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a source this cluster reads itself signs nothing: {error}");
}

#[tokio::test]
async fn a_source_lookup_style_the_job_does_not_understand_is_refused() {
    let mut job = pull_job();
    job.source.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3.clone();
    job.source.path = "sideways".to_string();
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "an S3 source has to say how its buckets are addressed: {error}");
}

#[tokio::test]
async fn a_job_must_name_the_bucket_it_copies_from() {
    let mut job = push_job();
    job.source.bucket = String::new();
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a job that does not say where it copies from copies nothing: {error}");
}

// ---------------------------------------------------------------------------
// What a copy needs before it copies: a remote end it can reach and a submitter it can name.
// ---------------------------------------------------------------------------

fn account() -> auth::Credentials {
    auth::Credentials { access_key: "worker-key".to_string(), secret_key: "secret".to_string(), parent_user: "worker-key".to_string(), ..Default::default() }
}

#[tokio::test]
async fn a_target_endpoint_whose_port_is_not_a_number_is_refused() {
    let mut job = push_job();
    job.target.endpoint = "https://target.example.com:not-a-port".to_string();
    let error = refused(&mut job).await;
    assert!(error.to_string().contains("invalid port"), "no client is built for an endpoint whose port is not a number: {error}");
}

#[tokio::test]
async fn a_target_of_a_kind_the_server_does_not_run_is_refused() {
    let mut job = push_job();
    job.target.type_ = BatchJobReplicateResourceType("ftp".to_string().into());
    let error = refused(&mut job).await;
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a job may only copy to an s3.lite cluster or an S3 service: {error}");
}

#[tokio::test]
async fn a_replication_job_whose_progress_cannot_be_read_never_starts_a_run() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    app.repl.set_instance_transport(far_end());
    let store = store();
    let definition = push_job();
    let request = Arc::new(BatchJobRequest { id: "job-1".to_string(), replicate: Some(definition.clone()), ..Default::default() });
    let report = BatchJobInfo { job_id: request.id.clone(), job_type: request.type_().to_string(), ..Default::default() }.get_job_report_path().expect("a replication job keeps a progress report");
    store.bad_reads.lock().unwrap().insert(report);

    let error = definition.start(&Ctx::background(), store, request, app).await.expect_err("a run that cannot read the progress of its job does not start");
    assert!(error.to_string().contains("loading job progress"), "the job says which step of its start failed: {error}");
}

#[tokio::test]
async fn a_copy_whose_submitter_is_no_longer_an_account_of_this_cluster_copies_nothing() {
    // The account that submitted the job was deleted before the run reached the version: the node cannot say who the
    // job acts as, so it neither pushes nor pulls.
    let submitted_with = account();
    let bound_in = state_with_policies(TestIam::holding("worker-key", UserIdentity { credentials: submitted_with.clone(), ..Default::default() }), Arc::new(TestBatchPolicies::default()));
    let submitter = new_batch_job_submitter_with(&AuthCtx::of(bound_in), &submitted_with).expect("a submitted job records the credential that submitted it");
    let app = state_with_policies(TestIam::empty_and_ready(), Arc::new(TestBatchPolicies::default()));
    let far = far_end();
    app.repl.set_instance_transport(far.clone());
    let store = store();
    let definition = push_job();
    let core = definition.connect(RemoteEndpoint::of_target(&definition.target), &app.repl, "job-1").expect("a client for the target of the job");
    let ctx = Ctx::background();
    let env = ReplicationEnv { ctx: &ctx, api: &*store, core: &core, actor: BatchActor { app, sub: &submitter } };
    let source = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), ..Default::default() };

    let error = definition.replicate_to_target(&env, &source, false).await.expect_err("a push whose submitter is gone is not a copy");
    assert!(is_batch_job_authz_error(&error), "the job ends with its own reason, not with a transport failure: {error}");
    let error = definition.replicate_from_source(&env, &source).await.expect_err("a pull whose submitter is gone is not a copy");
    assert!(is_batch_job_authz_error(&error), "the pull asks the same question first: {error}");
    assert!(far.requests().is_empty(), "the far end was never asked for the version: {:?}", far.requests());
    assert!(store.copies.lock().unwrap().is_empty(), "nothing was written here");
}

#[tokio::test]
async fn a_delete_the_submitter_may_not_read_is_never_sent_to_the_target() {
    let app = state_with_policies(TestIam::holding("worker-key", UserIdentity { credentials: account(), ..Default::default() }), Arc::new(TestBatchPolicies { mapped: Some(policy::Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[{"Effect":"Deny","Action":["s3:*"],"Resource":["*"]}]}"#).expect("a policy that allows nothing")), ..Default::default() }));
    let far = far_end();
    app.repl.set_instance_transport(far.clone());
    let store = store();
    let definition = push_job();
    let core = definition.connect(RemoteEndpoint::of_target(&definition.target), &app.repl, "job-1").expect("a client for the target of the job");
    let submitter = new_batch_job_submitter_with(&AuthCtx::of(app), &account()).expect("a submitted job records its credential");
    let ctx = Ctx::background();
    let env = ReplicationEnv { ctx: &ctx, api: &*store, core: &core, actor: BatchActor { app, sub: &submitter } };
    let marker = ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), delete_marker: true, ..Default::default() };

    let error = definition.replicate_to_target(&env, &marker, false).await.expect_err("the delete of a version the submitter may not read is refused");
    assert!(is_batch_job_authz_error(&error), "a denial of the submitter is a decision about the job: {error}");
    assert!(far.requests().is_empty(), "the target is never asked to remove what the submitter may not read: {:?}", far.requests());
}
