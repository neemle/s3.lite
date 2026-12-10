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

#[path = "batch_job_key_rotate_v1_tests/version_sse_tests.rs"]
mod version_sse_tests;
#[path = "batch_job_key_rotate_v1_tests/rotation_sse_tests.rs"]
mod rotation_sse_tests;
