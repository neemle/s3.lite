//! Batch key rotation: the definition, the actions a rotation needs, and runs over objects whose keys are sealed by the KMS.
use anyhow::{Result, anyhow};
use crate::common::{
    Failure, RecordingTransport, allow, bare_state, install_transport, request_head,
    root_credentials, submitter_of,
};
use s3lite_batch::batch_authz::{BatchJobSubmitter, is_batch_job_authz_error};
use s3lite_batch::batch_expire::is_err_object_locked;
use s3lite_batch::batch_handlers::BatchJobRequest;
use s3lite_batch::batch_job_info::BatchJobInfo;
use s3lite_batch::batch_retry::BatchActor;
use s3lite_batch::batch_rotate::{
    BatchJobKeyRotateEncryption, BatchJobKeyRotateFlags, BatchJobKeyRotateV1, BatchKeyRotateFilter,
    BatchKeyRotationJobError, BatchKeyRotationType, SSEKMS, SSES3, batch_key_rotate_context,
    batch_rotate_read,
};
use s3lite_config::internal::config;
use s3lite_config::internal::config::api;
use s3lite_crypto::internal::crypto::Type;
use s3lite_iam::AuthPorts;
use s3lite_ilm::RestoreObjectRequestValidate;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{EncryptionError, ObjectIO, pools, set_encryption_metadata};
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_service_core::cmd::hub_ports::{BatchRotatePools, KmsAccess};
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::domain::types::batch_job_common_types::{BatchJobKV, BatchJobNotification, BatchJobRetry};
use s3lite_types::domain::types::typed_errors::RequestError;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use crate::start_authorized::info_of;
use s3lite_ctx::Ctx;
use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::{crypto, kms};
use s3lite_services::pkg::policy;
use s3lite_testkit::services_server::TestServer;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

const KEY_ID: &str = "key-1";

fn install_kms(server: &TestServer) {
    let builtin = kms::new_builtin(KEY_ID, &[7u8; 32]).expect("builtin kms");
    server.app.cells.cfg.kms.svc_set(Some(Arc::new(*builtin)));
}

fn rotation(bucket: &str, kind: BatchKeyRotationType, key: &str) -> BatchJobKeyRotateV1 {
    BatchJobKeyRotateV1 {
        api_version: "v1".into(),
        bucket: bucket.into(),
        encryption: BatchJobKeyRotateEncryption { type_: kind, key: key.into(), context: String::new() },
        flags: BatchJobKeyRotateFlags { retry: BatchJobRetry { attempts: 2, delay: 1_000_000, ..Default::default() }, ..Default::default() },
        ..Default::default()
    }
}

fn head_with(headers: &[(&str, &str)]) -> ReqHead {
    let mut head = request_head("PUT", "/bucket/key");
    for (name, value) in headers {
        head.headers.insert(::http::HeaderName::from_bytes(name.as_bytes()).unwrap(), (*value).parse().unwrap());
    }
    head
}

/// The metadata an object carries when it is encrypted with SSE-S3 (`sse-s3`) or with the named KMS key (`sse-kms`).
async fn sealed_metadata(server: &TestServer, bucket: &str, object: &str, kind: &str) -> HashMap<String, String> {
    let head = match kind {
        "sse-s3" => head_with(&[("x-amz-server-side-encryption", "AES256")]),
        _ => head_with(&[("x-amz-server-side-encryption", "aws:kms"), ("x-amz-server-side-encryption-aws-kms-key-id", KEY_ID)]),
    };
    let mut metadata = HashMap::new();
    set_encryption_metadata(server.app.host_ports(), &head, bucket, object, &mut metadata).await.expect("sealed metadata");
    metadata
}

async fn put_encrypted(server: &TestServer, bucket: &str, object: &str, kind: &str) {
    let metadata = sealed_metadata(server, bucket, object, kind).await;
    server.put_object_with(bucket, object, b"data of the object", ObjectOptions { user_defined: metadata, ..Default::default() }).await;
}

async fn stored_metadata(server: &TestServer, bucket: &str, object: &str) -> HashMap<String, String> {
    server.objects().get_object_info(&Ctx::background(), bucket, object, ObjectOptions::default()).await.expect("object").user_defined
}

fn job_of(id: &str, rotate: BatchJobKeyRotateV1, submitter: BatchJobSubmitter) -> BatchJobRequest {
    BatchJobRequest { id: id.into(), user: "tester".into(), started: s3lite_time::Timestamp::now(), key_rotate: Some(rotate), submitter: Some(Arc::new(submitter)), ..Default::default() }
}

async fn run(server: &TestServer, job: BatchJobRequest) -> (Result<()>, BatchJobInfo) {
    let ctx = Ctx::background();
    let outcome = job.key_rotate.as_ref().unwrap().start(&ctx, server.objects(), job.clone(), server.app).await;
    let mut stored = info_of(&job);
    stored.load(&ctx, &*server.objects(), &job).await.expect("report of the job");
    (outcome, stored)
}

#[test]
fn the_actions_of_a_rotation_name_the_encryption_it_leaves() {
    let plain_object = ObjectInfo { name: "k".into(), user_tags: "a=b".into(), ..Default::default() };
    let to_s3 = rotation("bucket", SSES3, "");
    let actions = to_s3.rotate_authz_requests(&plain_object);
    assert_eq!(actions.iter().map(|asked| asked.action).collect::<Vec<_>>(), vec![policy::GET_OBJECT_ACTION, policy::GET_OBJECT_VERSION_ACTION, policy::PUT_OBJECT_ACTION]);
    assert!(actions.iter().all(|asked| asked.version_id == "null" && asked.tags == "a=b" && asked.bucket == "bucket"));
    assert!(actions[2].values.is_empty(), "nothing is encrypted nor requested");

    let s3_object = ObjectInfo { name: "k".into(), version_id: "v1".into(), user_defined: sealed_like("sse-s3"), ..Default::default() };
    let values = to_s3.rotate_authz_requests(&s3_object)[2].values.clone();
    assert_eq!(values["x-amz-server-side-encryption"], vec!["AES256".to_string()]);

    let to_kms = rotation("bucket", SSEKMS, "arn:aws:kms:key-1");
    let values = to_kms.rotate_authz_requests(&s3_object)[2].values.clone();
    assert_eq!(values["x-amz-server-side-encryption"], vec!["aws:kms".to_string()]);
    assert_eq!(values["x-amz-server-side-encryption-aws-kms-key-id"], vec!["arn:aws:kms:key-1".to_string()]);
    let without_key = rotation("bucket", SSEKMS, "");
    assert!(!without_key.rotate_authz_requests(&plain_object)[2].values.contains_key("x-amz-server-side-encryption-aws-kms-key-id"));
    let kms_object = ObjectInfo { user_defined: sealed_like("sse-kms"), ..Default::default() };
    assert_eq!(to_s3.rotate_authz_requests(&kms_object)[2].values["x-amz-server-side-encryption"], vec!["aws:kms".to_string()]);
}

/// Metadata that makes an object read as encrypted with the kind, without any usable key.
fn sealed_like(kind: &str) -> HashMap<String, String> {
    let name = if kind == "sse-s3" { crypto::META_SEALED_KEY_S3 } else { crypto::META_SEALED_KEY_KMS };
    HashMap::from([(name.to_string(), "sealed".to_string())])
}

#[test]
fn the_context_of_a_kms_key_is_a_base64_document_of_text_pairs() {
    use base64::Engine;
    let encode = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    assert!(batch_key_rotate_context("").unwrap().0.is_empty());
    assert_eq!(batch_key_rotate_context(&encode(br#"{"a":"b"}"#)).unwrap().0["a"], "b");
    assert!(batch_key_rotate_context(&encode(b"null")).unwrap().0.is_empty());
    assert!(batch_key_rotate_context("%%% not base64").is_err());
    let not_text = batch_key_rotate_context(&encode(&[0xff, 0xfe])).failure();
    assert!(not_text.to_string().contains("valid UTF-8"));
    assert!(batch_key_rotate_context(&encode(b"[1,2]")).is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_encryption_of_a_rotation_is_valid_with_a_type_a_clean_key_and_a_context() {
    let server = TestServer::start("rotate-encryption").await;
    install_kms(&server);
    let config = server.app.host_ports();
    rotation("b", SSES3, "").encryption.ensure_valid(config).await.unwrap();
    rotation("b", SSEKMS, KEY_ID).encryption.ensure_valid(config).await.unwrap();
    let context = rotation("b", SSEKMS, KEY_ID).encryption.validate(config).await.unwrap();
    assert!(context.0.is_empty());

    let unknown_type = rotation("b", BatchKeyRotationType("sse-c".into()), KEY_ID);
    assert!(s3lite_errkit::has(&unknown_type.encryption.validate(config).await.failure(), &RequestError::InvalidArgument));
    let spaced = rotation("b", SSEKMS, " key-1");
    assert!(s3lite_errkit::has(&spaced.encryption.validate(config).await.failure(), &crypto::SseError::InvalidEncryptionKeyID));
    let broken_context = BatchJobKeyRotateEncryption { context: "%%%".into(), ..rotation("b", SSEKMS, KEY_ID).encryption };
    assert!(broken_context.validate(config).await.is_err());
    // a state without a KMS cannot check the key: only the shape is checked
    let bare = bare_state();
    rotation("b", SSEKMS, KEY_ID).encryption.validate(bare.host_ports()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_definition_needs_a_version_a_bucket_a_kms_and_valid_filters() {
    let server = TestServer::start("rotate-valid").await;
    server.make_bucket("bucket").await;
    let ctx = Ctx::background();
    let api = server.objects();
    let job = BatchJobRequest::default();
    let valid = rotation("bucket", SSES3, "");

    // no KMS yet
    assert!(s3lite_errkit::has(&valid.ensure_valid(server.app.host_ports(), &ctx, &job, &*api).await.failure(), &EncryptionError::KMSNotConfigured));
    install_kms(&server);
    valid.ensure_valid(server.app.host_ports(), &ctx, &job, &*api).await.unwrap();

    let wrong_version = BatchJobKeyRotateV1 { api_version: "v2".into(), ..valid.clone() };
    assert!(s3lite_errkit::has(&wrong_version.ensure_valid(server.app.host_ports(), &ctx, &job, &*api).await.failure(), &RequestError::InvalidArgument));
    let no_bucket = rotation("", SSES3, "");
    assert!(s3lite_errkit::has(&no_bucket.ensure_valid(server.app.host_ports(), &ctx, &job, &*api).await.failure(), &RequestError::InvalidArgument));
    let missing = rotation("missing", SSES3, "");
    assert!(missing.ensure_valid(server.app.host_ports(), &ctx, &job, &*api).await.failure().to_string().contains("does not exist"));
    let bad_filter = BatchJobKeyRotateV1 { flags: BatchJobKeyRotateFlags { filter: BatchKeyRotateFilter { tags: vec![BatchJobKV { key: String::new(), value: "x".into(), ..Default::default() }], ..Default::default() }, ..Default::default() }, ..valid.clone() };
    assert!(bad_filter.ensure_valid(server.app.host_ports(), &ctx, &job, &*api).await.is_err());
    let bad_retry = BatchJobKeyRotateV1 { flags: BatchJobKeyRotateFlags { retry: BatchJobRetry { attempts: -1, ..Default::default() }, ..Default::default() }, ..valid.clone() };
    assert!(bad_retry.ensure_valid(server.app.host_ports(), &ctx, &job, &*api).await.is_err());
    let bad_encryption = rotation("bucket", BatchKeyRotationType("weird".into()), "");
    assert!(bad_encryption.ensure_valid(server.app.host_ports(), &ctx, &job, &*api).await.is_err());
    let error = BatchKeyRotationJobError { description: "text".into() };
    assert_eq!((error.error(), error.to_string()), ("text".to_string(), "text".to_string()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_that_cannot_be_rotated_is_refused_and_a_delete_marker_is_left_alone() {
    let server = TestServer::start("rotate-refused").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    let ctx = Ctx::background();
    let submitter = submitter_of(&server, &root_credentials());
    let actor = BatchActor { app: server.app, sub: &submitter };
    let api = server.objects();

    server.put_object("bucket", "plain", b"data").await;
    let plain = api.get_object_info(&ctx, "bucket", "plain", ObjectOptions::default()).await.unwrap();
    let error = rotation("bucket", SSES3, "").key_rotate(&ctx, &*api, plain, actor).await.failure();
    assert!(s3lite_errkit::has(&error, &EncryptionError::InvalidEncryptionParameters));

    put_encrypted(&server, "bucket", "kms-object", "sse-kms").await;
    let sealed = api.get_object_info(&ctx, "bucket", "kms-object", ObjectOptions::default()).await.unwrap();
    let error = rotation("bucket", SSES3, "").key_rotate(&ctx, &*api, sealed, actor).await.failure();
    assert!(s3lite_errkit::has(&error, &EncryptionError::InvalidEncryptionParameters), "an SSE-KMS object does not go back to SSE-S3");

    let marker = ObjectInfo { name: "gone".into(), delete_marker: true, ..Default::default() };
    rotation("bucket", SSES3, "").key_rotate(&ctx, &*api, marker, actor).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_is_sealed_again_with_the_new_key_and_keeps_its_tags_and_expiry() {
    let server = TestServer::start("rotate-object").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    let ctx = Ctx::background();
    let submitter = submitter_of(&server, &root_credentials());
    let actor = BatchActor { app: server.app, sub: &submitter };
    let api = server.objects();

    let mut metadata = sealed_metadata(&server, "bucket", "tagged", "sse-s3").await;
    metadata.insert("x-amz-tagging".into(), "team=blue".into());
    server.put_object_with("bucket", "tagged", b"data", ObjectOptions { user_defined: metadata, ..Default::default() }).await;
    let before = stored_metadata(&server, "bucket", "tagged").await;
    let info = api.get_object_info(&ctx, "bucket", "tagged", ObjectOptions::default()).await.unwrap();
    rotation("bucket", SSES3, "").key_rotate(&ctx, &*api, info, actor).await.unwrap();
    let after = stored_metadata(&server, "bucket", "tagged").await;
    assert_ne!(before.get(crypto::META_SEALED_KEY_S3), after.get(crypto::META_SEALED_KEY_S3), "the object key is sealed again");
    assert!(crypto::S3.is_encrypted(&after));
    assert_eq!(after.get("x-amz-tagging").map(String::as_str), Some("team=blue"));

    // an SSE-S3 object moves to SSE-KMS, and an SSE-KMS object to another context
    put_encrypted(&server, "bucket", "to-kms", "sse-s3").await;
    let info = api.get_object_info(&ctx, "bucket", "to-kms", ObjectOptions::default()).await.unwrap();
    rotation("bucket", SSEKMS, KEY_ID).key_rotate(&ctx, &*api, info, actor).await.unwrap();
    assert!(crypto::S3KMS.is_encrypted(&stored_metadata(&server, "bucket", "to-kms").await));

    put_encrypted(&server, "bucket", "kms-again", "sse-kms").await;
    use base64::Engine;
    let with_context = BatchJobKeyRotateV1 { encryption: BatchJobKeyRotateEncryption { context: base64::engine::general_purpose::STANDARD.encode(br#"{"team":"blue"}"#), ..rotation("bucket", SSEKMS, KEY_ID).encryption }, ..rotation("bucket", SSEKMS, KEY_ID) };
    let info = api.get_object_info(&ctx, "bucket", "kms-again", ObjectOptions::default()).await.unwrap();
    with_context.key_rotate(&ctx, &*api, info, actor).await.unwrap();
    assert!(crypto::S3KMS.is_encrypted(&stored_metadata(&server, "bucket", "kms-again").await));
    // a rotation that keeps the type and names no context keeps the one the object has
    let info = api.get_object_info(&ctx, "bucket", "kms-again", ObjectOptions::default()).await.unwrap();
    rotation("bucket", SSEKMS, KEY_ID).key_rotate(&ctx, &*api, info, actor).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_that_object_lock_protects_is_not_rotated() {
    let server = TestServer::start("rotate-locked").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    let mut metadata = sealed_metadata(&server, "bucket", "held", "sse-s3").await;
    metadata.insert("x-amz-object-lock-legal-hold".into(), "ON".into());
    server.put_object_with("bucket", "held", b"data", ObjectOptions { user_defined: metadata, ..Default::default() }).await;
    let submitter = submitter_of(&server, &root_credentials());
    let info = server.objects().get_object_info(&Ctx::background(), "bucket", "held", ObjectOptions::default()).await.unwrap();
    let error = rotation("bucket", SSES3, "").key_rotate(&Ctx::background(), &*server.objects(), info, BatchActor { app: server.app, sub: &submitter }).await.failure();
    assert!(is_err_object_locked(&error));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_submitter_that_may_not_write_cannot_rotate() {
    let server = TestServer::start("rotate-denied").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    put_encrypted(&server, "bucket", "secret", "sse-s3").await;
    let readonly = allow(&["s3:GetObject", "s3:GetObjectVersion"], &["arn:aws:s3:::*"]);
    let reader = server.add_user("reader", "reader-secret-key", Some(&readonly)).await;
    let submitter = submitter_of(&server, &reader);
    let info = server.objects().get_object_info(&Ctx::background(), "bucket", "secret", ObjectOptions::default()).await.unwrap();
    let error = rotation("bucket", SSES3, "").key_rotate(&Ctx::background(), &*server.objects(), info, BatchActor { app: server.app, sub: &submitter }).await.failure();
    assert!(is_batch_job_authz_error(&error));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_rotates_the_encrypted_objects_it_selects_and_skips_the_rest() {
    let server = TestServer::start("rotate-job").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    for index in 0..3 {
        put_encrypted(&server, "bucket", &format!("secret-{index}"), "sse-s3").await;
    }
    server.put_object("bucket", "plain", b"plain").await;
    let before = stored_metadata(&server, "bucket", "secret-0").await;
    server.app.batch.batch_config.write().key_rotation_workers_wait = Duration::from_millis(1);
    let job = job_of("job-rotate", rotation("bucket", SSES3, ""), submitter_of(&server, &root_credentials()));
    let (outcome, report) = run(&server, job).await;
    outcome.unwrap();
    server.app.batch.batch_config.write().key_rotation_workers_wait = Duration::ZERO;
    assert!(report.complete && !report.failed, "{}", report.failure_reason);
    assert_eq!(report.objects, 3);
    assert_ne!(before.get(crypto::META_SEALED_KEY_S3), stored_metadata(&server, "bucket", "secret-0").await.get(crypto::META_SEALED_KEY_S3));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_resumes_after_the_cursor_of_its_report() {
    let server = TestServer::start("rotate-resume").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    for key in ["a", "b", "c"] {
        put_encrypted(&server, "bucket", key, "sse-s3").await;
    }
    let before_a = stored_metadata(&server, "bucket", "a").await;
    let before_c = stored_metadata(&server, "bucket", "c").await;
    let job = job_of("job-rotate-resume", rotation("bucket", SSES3, ""), submitter_of(&server, &root_credentials()));
    let mut earlier = info_of(&job);
    earlier.object = "b".into();
    earlier.update_after(&Ctx::background(), &*server.objects(), Duration::ZERO, &job).await.unwrap();
    let (outcome, report) = run(&server, job).await;
    outcome.unwrap();
    assert!(report.complete);
    assert_eq!(before_a.get(crypto::META_SEALED_KEY_S3), stored_metadata(&server, "bucket", "a").await.get(crypto::META_SEALED_KEY_S3), "done by the earlier run");
    assert_ne!(before_c.get(crypto::META_SEALED_KEY_S3), stored_metadata(&server, "bucket", "c").await.get(crypto::META_SEALED_KEY_S3));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_the_job_cannot_rotate_makes_the_job_fail_after_its_attempts() {
    let server = TestServer::start("rotate-failing").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    put_encrypted(&server, "bucket", "secret", "sse-s3").await;
    let job = job_of("job-rotate-failing", rotation("bucket", SSES3, ""), submitter_of(&server, &root_credentials()));
    // the key service goes away while the job is queued
    server.app.cells.cfg.kms.svc_set(None);
    let (outcome, report) = run(&server, job).await;
    outcome.unwrap();
    assert!(report.failed && !report.complete, "{report:?}");
    assert_eq!(report.objects_failed, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_locked_object_is_counted_as_skipped_and_the_job_completes() {
    let server = TestServer::start("rotate-job-locked").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    let mut metadata = sealed_metadata(&server, "bucket", "held", "sse-s3").await;
    metadata.insert("x-amz-object-lock-legal-hold".into(), "ON".into());
    server.put_object_with("bucket", "held", b"data", ObjectOptions { user_defined: metadata, ..Default::default() }).await;
    let job = job_of("job-rotate-locked", rotation("bucket", SSES3, ""), submitter_of(&server, &root_credentials()));
    let (outcome, report) = run(&server, job).await;
    outcome.unwrap();
    assert!(report.complete);
    assert_eq!(report.versions_skipped_locked, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_of_a_submitter_without_permission_is_refused_and_one_over_a_missing_bucket_fails() {
    let server = TestServer::start("rotate-job-refused").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    put_encrypted(&server, "bucket", "secret", "sse-s3").await;
    let nobody = server.add_user("nobody", "nobody-secret-key", None).await;
    let job = job_of("job-rotate-nobody", rotation("bucket", SSES3, ""), submitter_of(&server, &nobody));
    let (outcome, report) = run(&server, job).await;
    outcome.unwrap();
    assert!(report.failed && report.failure_reason.contains("is not allowed"));

    let job = job_of("job-rotate-missing", rotation("missing", SSES3, ""), submitter_of(&server, &root_credentials()));
    let ctx = Ctx::background();
    let outcome = job.key_rotate.as_ref().unwrap().start(&ctx, server.objects(), job.clone(), server.app).await;
    assert!(outcome.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_of_a_cancelled_context_stops_with_its_cause() {
    let server = TestServer::start("rotate-job-cancelled").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    put_encrypted(&server, "bucket", "secret", "sse-s3").await;
    let job = job_of("job-rotate-cancelled", rotation("bucket", SSES3, ""), submitter_of(&server, &root_credentials()));
    let ctx = Ctx::background().child();
    ctx.cancel_with_cause(Some(anyhow!("the pool is shutting down")));
    let outcome = job.key_rotate.as_ref().unwrap().start(&ctx, server.objects(), job.clone(), server.app).await;
    assert!(outcome.is_err(), "a job of a context that ended does not complete");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_outcome_of_a_rotation_job_is_sent_to_its_endpoint() {
    let server = TestServer::start("rotate-notified").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    put_encrypted(&server, "bucket", "secret", "sse-s3").await;
    let transport = RecordingTransport::answering(200);
    install_transport(&server, transport.clone());
    let mut definition = rotation("bucket", SSES3, "");
    definition.flags.notify = BatchJobNotification { endpoint: "http://notify.example/rotated".into(), token: "Bearer t".into(), ..Default::default() };
    let (outcome, _) = run(&server, job_of("job-rotate-notified", definition.clone(), submitter_of(&server, &root_credentials()))).await;
    outcome.unwrap();
    assert_eq!(transport.seen.lock().len(), 1);

    install_transport(&server, RecordingTransport::answering(500));
    let (outcome, _) = run(&server, job_of("job-rotate-notified-again", definition, submitter_of(&server, &root_credentials()))).await;
    outcome.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rotation_over_several_pools_rewrites_the_copy_in_the_pool_that_holds_it() {
    let server = TestServer::start_pools("rotate-pools", 2).await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    put_encrypted(&server, "bucket", "secret", "sse-s3").await;
    let before = stored_metadata(&server, "bucket", "secret").await;
    let job = job_of("job-rotate-pools", rotation("bucket", SSES3, ""), submitter_of(&server, &root_credentials()));
    let (outcome, report) = run(&server, job).await;
    outcome.unwrap();
    assert!(report.complete && report.objects == 1, "{report:?}");
    assert_ne!(before.get(crypto::META_SEALED_KEY_S3), stored_metadata(&server, "bucket", "secret").await.get(crypto::META_SEALED_KEY_S3));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_version_of_an_object_is_read_from_the_pool_that_holds_it() {
    let server = TestServer::start_pools("rotate-read", 2).await;
    server.make_bucket("bucket").await;
    server.put_object("bucket", "k", b"data").await;
    let ctx = Ctx::background();
    let (info, pool) = batch_rotate_read(server.app.infra.pools.clone().as_deref().map(|pools| pools as &dyn BatchRotatePools), &ctx, &*server.objects(), "bucket", "k", ObjectOptions::default()).await.unwrap();
    assert_eq!(info.name, "k");
    assert!(pool >= 0);
    assert!(batch_rotate_read(server.app.infra.pools.clone().as_deref().map(|pools| pools as &dyn BatchRotatePools), &ctx, &*server.objects(), "bucket", "missing", ObjectOptions::default()).await.is_err());

    let single = TestServer::start("rotate-read-single").await;
    single.make_bucket("bucket").await;
    single.put_object("bucket", "k", b"data").await;
    let (_, pool) = batch_rotate_read(single.app.infra.pools.clone().as_deref().map(|pools| pools as &dyn BatchRotatePools), &ctx, &*single.objects(), "bucket", "k", ObjectOptions::default()).await.unwrap();
    assert_eq!(pool, -1);
}
