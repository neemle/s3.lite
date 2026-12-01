//! What a key rotation job decides before it touches a version: the actions it asks IAM for, which versions it may
//! rotate at all, and which job definitions it accepts from a submitter.
#![warn(unused_must_use)]

use super::*;
use base64::Engine;
use crate::batch_objects_tests::BatchObjects;
use crate::batch_rotate::batch_key_rotation_type::BatchKeyRotationType;
use crate::internal::{auth, kms};
use crate::internal::bucket::versioning;
use s3lite_service_core::cmd::BucketVersioningQueries;
use crate::tests::{TestBatchPolicies, TestIam, state_with_batch_authz};
use crate::{AuthCtx, BatchJobSubmitter, UserIdentity, new_batch_job_submitter_with};
use std::time::Duration;

// The process state with a builtin KMS key: a rotation may ask for SSE-KMS.
fn app_with_kms() -> &'static AppState {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    *app.cells.cfg.kms.write() = Some(Arc::from(kms::new_builtin("batch-key", &[7u8; 32]).expect("a builtin KMS key")));
    app
}

// The process state of a deployment without any KMS.
fn app_without_kms() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

// The object layer of a deployment that has the bucket of the job.
fn store() -> Arc<BatchObjects> {
    let store = Arc::new(BatchObjects::default());
    store.buckets.lock().unwrap().insert("photos".to_string());
    store
}

fn rotation(type_: BatchKeyRotationType, key: &str) -> BatchJobKeyRotateV1 {
    BatchJobKeyRotateV1 {
        api_version: BATCH_KEY_ROTATE_API_VERSION.to_string(),
        bucket: "photos".to_string(),
        encryption: BatchJobKeyRotateEncryption { type_, key: key.to_string(), ..Default::default() },
        ..Default::default()
    }
}

fn account() -> auth::Credentials {
    auth::Credentials { access_key: "worker-key".to_string(), secret_key: "secret".to_string(), parent_user: "worker-key".to_string(), ..Default::default() }
}

// The policy of the submitter: it may read a version and write it back.
fn allow_rotation() -> policy::Policy {
    policy::Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject","s3:GetObjectVersion","s3:PutObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#).expect("a valid policy document")
}

// A process state whose IAM answers for the submitter and allows the rotation.
fn state_with_authz() -> &'static AppState {
    state_with_batch_authz(TestIam::holding("worker-key", UserIdentity { credentials: account(), ..Default::default() }), TestBatchPolicies { mapped: Some(allow_rotation()), ..Default::default() })
}

// A key rotation job that records the credential that submitted it.
fn submitted_rotation_job(app: &'static AppState) -> BatchJobRequest {
    BatchJobRequest {
        id: "job-1".to_string(),
        key_rotate: Some(rotation(SSES3, "")),
        submitter: Some(Arc::new(new_batch_job_submitter_with(&AuthCtx::of(app), &account()).expect("a submitted job records its credential"))),
        ctx: Ctx::background(),
        ..Default::default()
    }
}

/// A version sealed with the SSE-S3 key: the metadata entry is what says how it is encrypted.
fn sse_s3_version() -> ObjectInfo {
    let mut user_defined = HashMap::new();
    user_defined.insert(crypto::META_SEALED_KEY_S3.to_string(), "sealed".to_string());
    ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), user_tags: "env=prod".to_string(), user_defined, ..Default::default() }
}

/// A version sealed with an SSE-KMS key.
fn sse_kms_version() -> ObjectInfo {
    let mut user_defined = HashMap::new();
    user_defined.insert(crypto::META_SEALED_KEY_KMS.to_string(), "sealed".to_string());
    ObjectInfo { name: "a.jpg".to_string(), version_id: "v-1".to_string(), user_defined, ..Default::default() }
}

fn encryption_of(values: &HashMap<String, Vec<String>>) -> Option<String> {
    values.get(&xhttp::AMZ_SERVER_SIDE_ENCRYPTION.to_lowercase()).and_then(|values| values.first().cloned())
}

fn kms_key_of(values: &HashMap<String, Vec<String>>) -> Option<String> {
    values.get(&xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID.to_lowercase()).and_then(|values| values.first().cloned())
}

#[tokio::test]
async fn a_rotation_job_without_a_notification_endpoint_notifies_nothing() {
    let app = app_without_kms();
    let rotate = BatchJobKeyRotateV1::default();
    let info = BatchJobInfo { job_id: "job-1".to_string(), ..Default::default() };

    rotate.notify(&app.repl, &Ctx::background(), &info).await.expect("without an endpoint there is nothing to notify");
}

#[test]
fn a_rotation_asks_to_read_the_version_and_to_write_it_back_under_the_same_version() {
    let rotate = rotation(SSES3, "");
    let requests = rotate.rotate_authz_requests(&sse_s3_version());

    let asked: Vec<(String, String)> = requests.iter().map(|request| (request.action.to_string(), request.version_id.clone())).collect();
    assert_eq!(asked, vec![("s3:GetObject".to_string(), "v-1".to_string()), ("s3:GetObjectVersion".to_string(), "v-1".to_string()), ("s3:PutObject".to_string(), "v-1".to_string())], "a rotation reads the version and puts it again in place");
    assert!(requests.iter().all(|request| request.bucket == "photos" && request.object == "a.jpg" && request.tags == "env=prod"), "every action is taken on the version as it is tagged");
    assert!(requests[..2].iter().all(|request| request.values.is_empty()), "a read brings no encryption of its own");
    assert!(!requests[2].values.is_empty(), "the write says what encryption it leaves behind");
}

#[test]
fn a_version_without_an_id_is_the_null_version_for_every_action() {
    let rotate = rotation(SSES3, "");
    let listed = ObjectInfo { name: "a.jpg".to_string(), ..Default::default() };

    let requests = rotate.rotate_authz_requests(&listed);
    assert_eq!(requests.len(), 3);
    assert!(requests.iter().all(|request| request.version_id == NULL_VERSION_ID), "a bucket without versions holds the null version");
}

#[test]
fn an_sse_s3_version_is_written_back_as_sse_s3() {
    let rotate = rotation(SSES3, "");

    let values = rotate.rewrite_encryption_values(&sse_s3_version());
    assert_eq!(encryption_of(&values).as_deref(), Some(xhttp::AMZ_ENCRYPTION_AES), "the same kind of encryption, with a new key");
    assert_eq!(values.len(), 1, "SSE-S3 names no key");
}

#[test]
fn a_job_that_asks_for_sse_kms_names_the_key_it_gives() {
    let rotate = rotation(SSEKMS, "my-key");

    let values = rotate.rewrite_encryption_values(&sse_s3_version());
    assert_eq!(encryption_of(&values).as_deref(), Some(xhttp::AMZ_ENCRYPTION_KMS), "a migration to SSE-KMS is authorized as SSE-KMS");
    assert_eq!(kms_key_of(&values).as_deref(), Some("my-key"), "the key the job names is the key the write must use");
}

#[test]
fn a_job_that_asks_for_sse_kms_without_a_key_leaves_the_default_key() {
    let rotate = rotation(SSEKMS, "");

    let values = rotate.rewrite_encryption_values(&sse_s3_version());
    assert_eq!(encryption_of(&values).as_deref(), Some(xhttp::AMZ_ENCRYPTION_KMS));
    assert_eq!(values.len(), 1, "a job that names no key asks for the default one");
}

#[test]
fn an_sse_kms_version_keeps_being_authorized_as_sse_kms() {
    let rotate = rotation(SSEKMS, "");

    let values = rotate.rewrite_encryption_values(&sse_kms_version());
    assert_eq!(encryption_of(&values).as_deref(), Some(xhttp::AMZ_ENCRYPTION_KMS), "the version is already SSE-KMS, whatever the job asked for");
    assert_eq!(values.len(), 1, "a job without a key does not name one");
}

#[test]
fn an_unencrypted_version_is_not_rotatable_and_says_so() {
    let rotate = rotation(SSES3, "");
    let plain = ObjectInfo { name: "a.jpg".to_string(), ..Default::default() };

    let error = rotate.check_rotatable(&plain).unwrap_err();
    assert!(s3lite_errkit::has(&error, &EncryptionError::InvalidEncryptionParameters), "there is no key to replace: {error}");
}

#[test]
fn an_sse_kms_version_is_not_rotated_by_a_job_that_asks_for_sse_s3() {
    let rotate = rotation(SSES3, "");

    let error = rotate.check_rotatable(&sse_kms_version()).unwrap_err();
    assert!(s3lite_errkit::has(&error, &EncryptionError::InvalidEncryptionParameters), "a job may not drop the customer's KMS key: {error}");
}

#[test]
fn the_rotation_remembers_whether_the_version_it_rotates_is_sse_kms() {
    let s3_job = rotation(SSES3, "");
    let kms_job = rotation(SSEKMS, "");

    assert_eq!(s3_job.check_rotatable(&sse_s3_version()).expect("an SSE-S3 version is rotatable"), false, "an SSE-S3 version is rotated with the default key");
    assert_eq!(kms_job.check_rotatable(&sse_kms_version()).expect("an SSE-KMS version is rotatable by an SSE-KMS job"), true, "an SSE-KMS version keeps its KMS kind");
}

#[tokio::test]
async fn a_delete_marker_and_an_already_purged_version_are_left_alone() {
    let app = app_without_kms();
    let store = store();
    let ctx = Ctx::background();
    let submitter = BatchJobSubmitter::default();
    let actor = BatchActor { app, sub: &submitter };
    let rotate = rotation(SSES3, "");

    let marker = ObjectInfo { name: "a.jpg".to_string(), delete_marker: true, ..Default::default() };
    rotate.key_rotate(&ctx, &*store, marker, actor).await.expect("a delete marker has no key to rotate");
    let purged = ObjectInfo { name: "b.jpg".to_string(), version_purge_status: s3lite_bucket_rules::domain::bucket_rules::replication::VersionPurgeStatusType("COMPLETED".to_string()), ..Default::default() };
    rotate.key_rotate(&ctx, &*store, purged, actor).await.expect("a purged version is already gone");
    assert!(store.reads.lock().unwrap().is_empty() && store.write_paths.lock().unwrap().is_empty(), "nothing was read or written for a version that needs no rotation");
}

#[tokio::test]
async fn a_version_that_cannot_be_rotated_is_refused_before_anything_is_locked() {
    let app = app_without_kms();
    let store = store();
    let submitter = BatchJobSubmitter::default();
    let rotate = rotation(SSES3, "");

    let plain = ObjectInfo { name: "a.jpg".to_string(), ..Default::default() };
    let error = rotate.key_rotate(&Ctx::background(), &*store, plain, BatchActor { app, sub: &submitter }).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &EncryptionError::InvalidEncryptionParameters), "an unencrypted version has no key to rotate: {error}");
}

#[tokio::test]
async fn a_job_of_another_api_version_or_without_a_bucket_is_not_a_rotation() {
    let app = app_with_kms();
    let store = store();
    let job = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };

    let other_version = BatchJobKeyRotateV1 { api_version: "v2".to_string(), bucket: "photos".to_string(), ..Default::default() };
    let error = other_version.ensure_valid(app.host_ports(), &Ctx::background(), &job, &*store).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "only v1 of the job is understood: {error}");

    let no_bucket = BatchJobKeyRotateV1 { api_version: BATCH_KEY_ROTATE_API_VERSION.to_string(), ..Default::default() };
    let error = no_bucket.ensure_valid(app.host_ports(), &Ctx::background(), &job, &*store).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a rotation without a source bucket rotates nothing: {error}");
}

#[tokio::test]
async fn a_rotation_of_a_bucket_that_is_not_there_is_refused_with_its_own_message() {
    let app = app_with_kms();
    let job = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };
    let rotate = rotation(SSES3, "");

    let error = rotate.ensure_valid(app.host_ports(), &Ctx::background(), &job, &BatchObjects::default()).await.unwrap_err();
    assert!(error.to_string().contains("The specified source bucket does not exist"), "the submitter is told which part of its job is wrong: {error}");
}

#[tokio::test]
async fn a_bucket_index_that_cannot_answer_is_an_error_and_not_a_missing_bucket() {
    let app = app_with_kms();
    let store = store();
    *store.bucket_error.lock().unwrap() = true;
    let job = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };
    let rotate = rotation(SSES3, "");

    let error = rotate.ensure_valid(app.host_ports(), &Ctx::background(), &job, &*store).await.unwrap_err();
    assert_eq!(error.to_string(), "the bucket index is not readable", "the outage of the store is reported as it is: {error}");
}

#[tokio::test]
async fn a_rotation_that_asks_for_a_key_needs_a_kms() {
    let app = app_without_kms();
    let store = store();
    let job = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };
    let rotate = rotation(SSES3, "");

    let error = rotate.ensure_valid(app.host_ports(), &Ctx::background(), &job, &*store).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &EncryptionError::KMSNotConfigured), "the server cannot re-encrypt anything without a KMS: {error}");
}

#[tokio::test]
async fn a_rotation_definition_that_asks_for_sse_s3_is_accepted_as_it_is() {
    let app = app_with_kms();
    let store = store();
    let job = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };
    let rotate = rotation(SSES3, "");

    rotate.ensure_valid(app.host_ports(), &Ctx::background(), &job, &*store).await.expect("an SSE-S3 rotation of an existing bucket is a valid job");
}

#[tokio::test]
async fn an_encryption_that_is_neither_sse_s3_nor_sse_kms_is_not_a_rotation() {
    let app = app_with_kms();

    let unknown = BatchJobKeyRotateEncryption { type_: BatchKeyRotationType("sse-c".into()), ..Default::default() };
    let error = unknown.ensure_valid(app.host_ports()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &RequestError::InvalidArgument), "a key rotation changes the server key, not a customer one: {error}");

    let spaces = BatchJobKeyRotateEncryption { type_: SSEKMS, key: " key ".to_string(), ..Default::default() };
    let error = spaces.ensure_valid(app.host_ports()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &crypto::SseError::InvalidEncryptionKeyID), "a key id with spaces is a typo, not a key: {error}");
}

#[tokio::test]
async fn an_sse_kms_rotation_asks_the_kms_whether_it_knows_the_key() {
    let app = app_with_kms();

    let context = base64::engine::general_purpose::STANDARD.encode(br#"{"team":"blue"}"#);
    let with_key = BatchJobKeyRotateEncryption { type_: SSEKMS, key: "batch-key".to_string(), context, ..Default::default() };
    with_key.validate(app.host_ports()).await.expect("the builtin key is there, so the job may name it");

    let unknown_key = BatchJobKeyRotateEncryption { type_: SSEKMS, key: "no-such-key".to_string(), ..Default::default() };
    let error = unknown_key.ensure_valid(app.host_ports()).await.unwrap_err();
    assert!(!error.to_string().is_empty(), "the KMS said it does not know that key: {error}");
}

#[tokio::test]
async fn a_filter_entry_without_a_key_and_a_negative_retry_are_refused() {
    let app = app_with_kms();
    let store = store();
    let job = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };

    let mut rotate = rotation(SSES3, "");
    rotate.flags.filter.tags = vec![BatchJobKV { value: "pick*".to_string(), ..Default::default() }];
    let error = rotate.ensure_valid(app.host_ports(), &Ctx::background(), &job, &*store).await.unwrap_err();
    assert!(error.to_string().contains("key can't be empty"), "a tag filter without a key matches nothing: {error}");

    let mut rotate = rotation(SSES3, "");
    rotate.flags.filter.metadata = vec![BatchJobKV { value: "image/*".to_string(), ..Default::default() }];
    let error = rotate.ensure_valid(app.host_ports(), &Ctx::background(), &job, &*store).await.unwrap_err();
    assert!(error.to_string().contains("key can't be empty"), "a metadata filter without a key matches nothing: {error}");

    let mut rotate = rotation(SSES3, "");
    rotate.flags.retry.attempts = -1;
    let error = rotate.ensure_valid(app.host_ports(), &Ctx::background(), &job, &*store).await.unwrap_err();
    assert!(error.to_string().contains("Invalid arguments specified"), "a negative number of attempts is not a retry plan: {error}");

    let mut rotate = rotation(SSES3, "");
    rotate.flags.filter.tags = vec![BatchJobKV { key: "name".to_string(), ..Default::default() }];
    rotate.ensure_valid(app.host_ports(), &Ctx::background(), &job, &*store).await.expect("a filter that names its key is accepted");
}

#[tokio::test]
async fn a_rotation_job_whose_report_says_it_is_done_is_never_run_again() {
    let app = state_with_authz();
    let store = store();
    let rotate = rotation(SSES3, "");
    let job = submitted_rotation_job(app);
    let mut info = BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), complete: true, ..Default::default() };
    info.update_after(&Ctx::background(), &*store, Duration::from_secs(0), &job).await.expect("the report of a finished job is on the volume");

    rotate.start(&Ctx::background(), store.clone(), job, app).await.expect("a finished job ends without running");
    assert!(store.walks.lock().unwrap().is_empty(), "the bucket of a finished job is not walked again");
}

#[tokio::test]
async fn an_sse_kms_rotation_of_a_deployment_without_a_kms_is_not_refused_here() {
    let context = base64::engine::general_purpose::STANDARD.encode(br#"{"team":"blue"}"#);
    let with_context = BatchJobKeyRotateEncryption { type_: SSEKMS, key: "batch-key".to_string(), context, ..Default::default() };

    let context = with_context.validate(app_without_kms().host_ports()).await.expect("a deployment without a KMS cannot probe the key, so validation only reads the context");
    assert_eq!(context.0.get("team").map(String::as_str), Some("blue"), "the context of the job is still the context the rotation will use");
}

#[tokio::test]
async fn a_rotation_context_that_is_not_a_base64_map_is_refused_before_the_key_is_probed() {
    let app = app_with_kms();

    let broken = BatchJobKeyRotateEncryption { type_: SSEKMS, key: "batch-key".to_string(), context: "not base64 !!".to_string(), ..Default::default() };
    let error = broken.validate(app.host_ports()).await.expect_err("the context of a job is stored base64 encoded, so it has to decode");

    assert!(!error.to_string().is_empty(), "the decode error is what the job is told: {error}");
}

// The versioning of the buckets: a rotation only asks what the bucket of its job is.
struct Versioning(versioning::Versioning);
s3lite_service_core::impl_hub_any!(Versioning);

#[async_trait::async_trait]
impl BucketVersioningQueries for Versioning {
    async fn enabled(&self, _: &str) -> bool { self.0.enabled() }
    async fn prefix_enabled(&self, _: &str, prefix: &str) -> bool { self.0.prefix_enabled(prefix) }
    async fn suspended(&self, _: &str) -> bool { self.0.suspended() }
    async fn prefix_suspended(&self, _: &str, prefix: &str) -> bool { self.0.prefix_suspended(prefix) }
    async fn get_value(&self, _: &str) -> anyhow::Result<versioning::Versioning> { Ok(self.0.clone()) }
}

// A process state whose submitter may both list the bucket of the job and rewrite its versions.
fn state_with_start_authz() -> &'static AppState {
    let allow = policy::Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:ListBucket","s3:ListBucketVersions"],"Resource":["arn:aws:s3:::photos"]},{"Effect":"Allow","Action":["s3:GetObject","s3:GetObjectVersion","s3:PutObject"],"Resource":["arn:aws:s3:::photos/*"]}]}"#).expect("a valid policy document");
    state_with_batch_authz(TestIam::holding("worker-key", UserIdentity { credentials: account(), ..Default::default() }), TestBatchPolicies { mapped: Some(allow), ..Default::default() })
}

#[tokio::test]
async fn a_rotation_job_that_has_never_run_walks_its_bucket_and_settles_its_report() {
    let app = state_with_start_authz();
    let store = store();
    let rotate = rotation(SSES3, "");
    let job = submitted_rotation_job(app);
    let report = BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), ..Default::default() }.get_job_report_path().expect("a key rotation job writes a rotation report");

    rotate.start(&Ctx::background(), store.clone(), job, app).await.expect("a job that never ran starts a run");

    assert_eq!(*store.walks.lock().unwrap(), vec![("photos".to_string(), String::new())], "the run walks the whole bucket of the job");
    assert!(store.documents.lock().unwrap().contains_key(&report), "the run left the state of the job in the meta volume");
    assert!(store.copies.lock().unwrap().is_empty(), "a bucket with no version rotated nothing");
}

#[tokio::test]
async fn an_sse_kms_rotation_naming_a_key_this_deployment_does_not_have_is_refused_before_it_starts() {
    let app = app_with_kms();
    let store = store();
    let job = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };

    let rotate = rotation(SSEKMS, "no-such-key");
    let error = rotate.ensure_valid(app.host_ports(), &Ctx::background(), &job, &*store).await.expect_err("the submitter named a key the KMS of this server does not hold");
    assert!(!error.to_string().is_empty(), "the KMS says it does not know that key: {error}");
}

#[tokio::test]
async fn a_rotation_of_a_run_that_has_stopped_never_takes_the_name_lock_of_its_version() {
    let app = app_with_kms();
    app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(Versioning(versioning::Versioning::default()))));
    let store = store();
    let ctx = Ctx::background();
    ctx.cancel();

    let submitter = BatchJobSubmitter::default();
    let rotate = rotation(SSES3, "");
    let error = rotate.key_rotate(&ctx, &*store, sse_s3_version(), BatchActor { app, sub: &submitter }).await.expect_err("a run that is over takes no lock of its own");
    assert!(error.to_string().contains("cancel"), "the name lock is refused for a run that has stopped: {error}");
    assert!(store.copies.lock().unwrap().is_empty() && store.write_paths.lock().unwrap().is_empty(), "a version whose name lock was never taken is neither read nor rewritten");
}

#[tokio::test]
async fn a_rotation_job_whose_progress_cannot_be_read_never_starts_a_run() {
    let app = state_with_start_authz();
    let store = store();
    let rotate = rotation(SSES3, "");
    let job = submitted_rotation_job(app);
    let report = BatchJobInfo { job_id: job.id.clone(), job_type: job.type_().to_string(), ..Default::default() }.get_job_report_path().expect("a key rotation job writes a rotation report");
    store.bad_reads.lock().unwrap().insert(report);

    let error = rotate.start(&Ctx::background(), store.clone(), job, app).await.expect_err("a run that cannot read the progress of its job does not start");
    assert!(error.to_string().contains("loading job progress"), "the job says which step of its start failed: {error}");
    assert!(store.walks.lock().unwrap().is_empty(), "the bucket of the job was never walked");
}

// The worker count of a rotation is read from the server environment once per run, so a server configured with no
// workers is exercised in a child of the test binary.
const NO_WORKERS_CHILD: &str = "S3LITE_BATCH_KEYROTATION_NO_WORKERS_START_UNIT_CHILD";
const NO_WORKERS_TEST: &str = "batch_rotate::batch_job_key_rotate_v1::batch_job_key_rotate_v1_tests::a_rotation_job_of_a_server_configured_without_workers_never_starts";

#[tokio::test]
async fn a_rotation_job_of_a_server_configured_without_workers_never_starts() {
    if std::env::var_os(NO_WORKERS_CHILD).is_some() {
        let app = state_with_start_authz();
        let error = rotation(SSES3, "").start(&Ctx::background(), store(), submitted_rotation_job(app), app).await.expect_err("a run cannot be built with zero workers");
        assert_eq!(error.to_string(), "n must be > 0", "the server says what it refused about the configured count: {error}");
        return;
    }

    let output = std::process::Command::new(std::env::current_exe().expect("the test binary itself"))
        .args(["--exact", NO_WORKERS_TEST, "--nocapture"])
        .env(NO_WORKERS_CHILD, "1")
        .env("_S3LITE_BATCH_KEYROTATION_WORKERS", "0")
        .output()
        .expect("the child could not be run");
    assert!(output.status.success(), "the child did not see the refusal it was sent to look for: {}", String::from_utf8_lossy(&output.stdout));
}
