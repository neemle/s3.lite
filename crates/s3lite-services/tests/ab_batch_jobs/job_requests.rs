//! The request of a batch job: what kind it is, where it is stored, how it is checked before it is stored and how a stored
//! manifest is read back.
use crate::common::{Failure, request, root_credentials, submitter_of};
use s3lite_batch::batch_authz::{BatchJobAuthzError, BatchJobSubmitter};
use s3lite_batch::batch_expire::{BatchJobExpire, BatchJobExpireFilter};
use s3lite_batch::batch_handlers::{
    BATCH_JOB_ENVELOPE, BatchJobPrefix, BatchJobRequest, REDACTED_TEXT, batch_job_info_json,
    get_job_path, lookup_style,
};
use s3lite_batch::batch_job_info::BatchJobInfo;
use s3lite_batch::batch_replicate::{
    BatchJobReplicateCredentials, BatchJobReplicateFlags, BatchJobReplicateSource,
    BatchJobReplicateTarget, BatchJobReplicateV1,
};
use s3lite_batch::batch_rotate::{BatchJobKeyRotateFlags, BatchJobKeyRotateV1};
use s3lite_config::internal::config::api;
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{BucketConfigUpdates, BucketMetadataStore, EncryptionError, read_config, save_config};
use s3lite_service_core::cmd::batch_types::{BatchError, BatchReplicationJobError};
use s3lite_service_core::cmd::hub_ports::{RemoteTargetAdministration, ReplicationStatsUpdates, TierConfigEditing};
use s3lite_types::domain::types::batch_job_common_types::BatchJobNotification;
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
use crate::start_authorized::expire_job;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types;
use s3lite_testkit::services_server::TestServer;

fn expire_request(id: &str, bucket: &str) -> BatchJobRequest {
    BatchJobRequest { id: id.into(), user: "alice".into(), started: s3lite_time::Timestamp::now(), expire: Some(BatchJobExpire { api_version: "v1".into(), bucket: bucket.into(), rules: vec![BatchJobExpireFilter { type_: "object".into(), ..Default::default() }], ..Default::default() }), ..Default::default() }
}

#[test]
fn the_kind_of_a_job_is_the_section_it_defines() {
    let kind = |request: &BatchJobRequest| request.type_().to_string();
    assert_eq!(kind(&BatchJobRequest { replicate: Some(Default::default()), ..Default::default() }), admin_types::BATCH_JOB_REPLICATE.to_string());
    assert_eq!(kind(&BatchJobRequest { key_rotate: Some(Default::default()), ..Default::default() }), admin_types::BATCH_JOB_KEY_ROTATE.to_string());
    assert_eq!(kind(&BatchJobRequest { expire: Some(Default::default()), ..Default::default() }), admin_types::BATCH_JOB_EXPIRE.to_string());
    assert_eq!(kind(&BatchJobRequest::default()), "unknown");
}

#[test]
fn the_report_of_a_job_is_stored_under_its_id_by_its_kind() {
    let request = |kind: &str| match kind {
        "replicate" => BatchJobRequest { id: "j".into(), replicate: Some(Default::default()), ..Default::default() },
        "rotate" => BatchJobRequest { id: "j".into(), key_rotate: Some(Default::default()), ..Default::default() },
        _ => BatchJobRequest { id: "j".into(), expire: Some(Default::default()), ..Default::default() },
    };
    assert_eq!(request("replicate").get_job_report_path().unwrap(), "batch-jobs/reports/j/batch-replicate.bin");
    assert_eq!(request("rotate").get_job_report_path().unwrap(), "batch-jobs/reports/j/batch-rotate.bin");
    assert_eq!(request("expire").get_job_report_path().unwrap(), "batch-jobs/reports/j/batch-expire.bin");
    assert!(BatchJobRequest::default().get_job_report_path().is_err());
    assert_eq!(get_job_path(&request("expire")), "batch-jobs/j");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_is_checked_by_its_kind_before_it_is_stored() {
    let server = TestServer::start("request-valid").await;
    server.make_bucket("bucket").await;
    let ctx = Ctx::background();
    let api = server.objects();

    let mut valid = expire_request("job-valid", "bucket");
    valid.ensure_valid(server.app, &ctx, &*api).await.unwrap();
    let mut missing = expire_request("job-missing", "missing");
    assert!(missing.ensure_valid(server.app, &ctx, &*api).await.is_err());
    let mut kindless = BatchJobRequest::default();
    assert!(s3lite_errkit::has(&kindless.ensure_valid(server.app, &ctx, &*api).await.failure(), &RequestError::InvalidArgument));
    let mut rotate = BatchJobRequest { key_rotate: Some(BatchJobKeyRotateV1 { api_version: "v1".into(), bucket: "bucket".into(), ..Default::default() }), ..Default::default() };
    assert!(s3lite_errkit::has(&rotate.ensure_valid(server.app, &ctx, &*api).await.failure(), &EncryptionError::KMSNotConfigured));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_is_stored_and_read_back_and_deleted() {
    let server = TestServer::start("request-save").await;
    server.make_bucket("bucket").await;
    let ctx = Ctx::background();
    let api = server.objects();

    let mut kindless = BatchJobRequest { id: "kindless".into(), ..Default::default() };
    assert!(s3lite_errkit::has(&kindless.save(server.app, &ctx, &*api).await.failure(), &RequestError::InvalidArgument));
    let mut invalid = expire_request("job-invalid", "missing");
    assert!(invalid.save(server.app, &ctx, &*api).await.is_err());

    let mut request = expire_request("job-saved", "bucket");
    request.save(server.app, &ctx, &*api).await.unwrap();
    let mut loaded = BatchJobRequest::default();
    loaded.load(&ctx, &*api, &get_job_path(&request)).await.unwrap();
    assert_eq!((loaded.id.as_str(), loaded.user.as_str()), ("job-saved", "alice"));
    assert_eq!(loaded.expire.as_ref().unwrap().bucket, "bucket");

    // a job with a submitter is stored behind the envelope that old binaries refuse
    let mut owned = expire_job("job-owned", "bucket", Some(submitter_of(&server, &root_credentials())));
    owned.save(server.app, &ctx, &*api).await.unwrap();
    let stored = read_config(&ctx, &api, &get_job_path(&owned)).await.unwrap();
    assert!(stored.starts_with(BATCH_JOB_ENVELOPE.as_bytes()));
    let mut reloaded = BatchJobRequest::default();
    reloaded.load(&ctx, &*api, &get_job_path(&owned)).await.unwrap();
    assert_eq!(reloaded.id, "job-owned");

    request.delete(&ctx, &*api).await.unwrap();
    let mut gone = BatchJobRequest::default();
    assert!(s3lite_errkit::has(&gone.load(&ctx, &*api, &get_job_path(&request)).await.failure(), &BatchError::NoSuchJob));
    request.delete(&ctx, &*api).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_manifest_that_cannot_be_read_is_invalid_and_says_why() {
    let server = TestServer::start("request-load").await;
    let ctx = Ctx::background();
    let api = server.objects();
    let mut request = BatchJobRequest::default();

    save_config(&ctx, &api, "batch-jobs/future", b"SILO-BATCH\x09whatever").await.unwrap();
    let error = request.load(&ctx, &*api, "batch-jobs/future").await.failure();
    assert!(s3lite_errkit::has(&error, &BatchError::InvalidBatchJobManifest));
    assert!(error.to_string().contains("unsupported batch job envelope version"), "{error}");

    save_config(&ctx, &api, "batch-jobs/garbage", b"this is not msgpack at all").await.unwrap();
    let error = request.load(&ctx, &*api, "batch-jobs/garbage").await.failure();
    assert!(s3lite_errkit::has(&error, &BatchError::InvalidBatchJobManifest));

    let nameless = BatchJobRequest::default().marshal_msg(Vec::new()).unwrap();
    save_config(&ctx, &api, "batch-jobs/nameless", &nameless).await.unwrap();
    let error = request.load(&ctx, &*api, "batch-jobs/nameless").await.failure();
    assert!(error.to_string().contains("missing job ID"), "{error}");
}

#[test]
fn a_report_is_redacted_of_every_secret_without_changing_the_job() {
    let request = BatchJobRequest {
        id: "j".into(),
        replicate: Some(BatchJobReplicateV1 {
            source: BatchJobReplicateSource { creds: BatchJobReplicateCredentials { access_key: "a".into(), secret_key: "s".into(), session_token: "t".into() }, ..Default::default() },
            target: BatchJobReplicateTarget { creds: BatchJobReplicateCredentials { access_key: "a".into(), secret_key: "s".into(), session_token: String::new() }, ..Default::default() },
            flags: BatchJobReplicateFlags { notify: BatchJobNotification { token: "n".into(), ..Default::default() }, ..Default::default() },
            ..Default::default()
        }),
        key_rotate: Some(BatchJobKeyRotateV1 { flags: BatchJobKeyRotateFlags { notify: BatchJobNotification { token: "n".into(), ..Default::default() }, ..Default::default() }, ..Default::default() }),
        expire: Some(BatchJobExpire { notification_cfg: BatchJobNotification { token: "n".into(), ..Default::default() }, ..Default::default() }),
        submitter: Some(std::sync::Arc::new(BatchJobSubmitter { access_key: "alice".into(), ..Default::default() })),
        ..Default::default()
    };
    let redacted = request.redacted().unwrap();
    let replicate = redacted.replicate.unwrap();
    assert_eq!((replicate.source.creds.secret_key.as_str(), replicate.source.creds.session_token.as_str()), (REDACTED_TEXT, REDACTED_TEXT));
    assert_eq!((replicate.target.creds.secret_key.as_str(), replicate.target.creds.session_token.as_str(), replicate.source.creds.access_key.as_str()), (REDACTED_TEXT, "", "a"));
    assert_eq!(replicate.flags.notify.token, REDACTED_TEXT);
    assert_eq!(redacted.key_rotate.unwrap().flags.notify.token, REDACTED_TEXT);
    assert_eq!(redacted.expire.unwrap().notification_cfg.token, REDACTED_TEXT);
    assert!(redacted.submitter.is_none());
    assert_eq!(request.replicate.as_ref().unwrap().source.creds.secret_key, "s", "the job itself is not changed");
    assert!(request.submitter.is_some());

    let plain = BatchJobRequest::default().redacted().unwrap();
    assert!(plain.replicate.is_none() && plain.key_rotate.is_none() && plain.expire.is_none());
}

#[test]
fn a_prefix_is_given_as_text_or_as_a_list() {
    let one: BatchJobPrefix = serde_json::from_str("\"logs/\"").unwrap();
    assert_eq!(one.prefixes(), vec!["logs/".to_string()]);
    let many: BatchJobPrefix = serde_json::from_str("[\"a/\", \"b/\"]").unwrap();
    assert_eq!(many.prefixes(), vec!["a/".to_string(), "b/".to_string()]);
    assert!(serde_json::from_str::<BatchJobPrefix>("5").is_err());
}

#[test]
fn the_json_of_a_job_report_leaves_out_the_cursor_and_the_version() {
    let info = BatchJobInfo { version: 1, job_id: "j".into(), bucket: "b".into(), object: "o".into(), objects: 3, ..Default::default() };
    let json: serde_json::Value = serde_json::from_slice(&batch_job_info_json(&info).unwrap()).unwrap();
    assert_eq!(json["jobID"], "j");
    assert_eq!(json["objects"], 3);
    for hidden in ["Version", "Bucket", "Object"] {
        assert!(json.get(hidden).is_none(), "{hidden}");
    }
}

#[test]
fn the_names_of_the_errors_of_a_job_are_their_messages() {
    assert_eq!(BatchError::NoSuchJob.to_string(), "no such job");
    assert_eq!(BatchError::InvalidBatchJobManifest.to_string(), "invalid batch job manifest");
    let error = BatchReplicationJobError { code: "Code".into(), description: "described".into(), http_status_code: 400 };
    assert_eq!((error.error(), error.to_string()), ("described".to_string(), "described".to_string()));
    let authz = BatchJobAuthzError { reason: "no".into() };
    assert_eq!((authz.error(), authz.to_string()), ("no".to_string(), "no".to_string()));
    assert_eq!(lookup_style("on"), s3lite_services::s3_client::BUCKET_LOOKUP_PATH);
    assert_eq!(lookup_style("off"), s3lite_services::s3_client::BUCKET_LOOKUP_DNS);
    assert_eq!(lookup_style("auto"), s3lite_services::s3_client::BUCKET_LOOKUP_AUTO);
}
