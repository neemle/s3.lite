use super::*;
use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, headers, request_with_metadata};
use crate::errors::from_code;
use crate::s3::Adapter;
use bytes::Bytes;
use http::{Method, Request, Response, StatusCode};
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper, full_body};
use s3lite_services::admin_types::BucketTarget;
use s3lite_services::cmd::{AppState, TargetClient, install_site_replication, new_bucket_target_sys, site_replication_system};
use s3lite_services::internal::auth::Credentials;
use s3lite_services::internal::bucket::versioning;
use s3lite_services::s3_client as client;
use s3lite_types::cmd::BucketInfo;
use s3s::S3;
use std::sync::Arc;

const BUCKET: &str = "records";
const DESTINATION: &str = "arn:aws:s3:::replica-records";
const TARGET_ARN: &str = "arn:s3lite:replication:us-east-1:records-peer:replica-records";
const ENDPOINT: &str = "127.0.0.1:9100";
const XML: &[u8] = b"<ReplicationConfiguration><Role>arn:aws:iam::123456789012:role/replicate</Role><Rule>\
    <ID>archive</ID><Priority>1</Priority><Status>Enabled</Status><Filter><Prefix>archive/</Prefix></Filter>\
    <Destination><Bucket>arn:aws:s3:::replica-records</Bucket></Destination>\
    <DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication></Rule></ReplicationConfiguration>";

fn request<T>(api: &str, method: Method, input: T, script: ScriptMetadata) -> (S3Request<T>, Arc<ScriptMetadata>) {
    let (request, _, metadata) = request_with_metadata(
        api,
        (BUCKET, ""),
        method,
        "/records?replication",
        headers(&[]),
        input,
        ScriptedObjects {
            bucket: Some(BucketInfo::default()),
            ..Default::default()
        },
        ScriptPolicy::default(),
        script,
    );
    (request, metadata)
}

#[tokio::test]
async fn deleting_replication_surfaces_a_quorum_failure_while_clearing_target_metadata() {
    use s3lite_types::cmd::InsufficientWriteQuorum;
    use s3lite_types::reloc::api_errors::ERR_SLOW_DOWN_WRITE;

    let (request, metadata) = request(
        "DeleteBucketReplication",
        Method::DELETE,
        DeleteBucketReplicationInput { bucket: BUCKET.into(), ..Default::default() },
        ScriptMetadata::default(),
    );
    let state = Prepared::of(&request.extensions).state;
    let background = Ctx::background().child();
    background.cancel();
    state.repl.bucket_target_sys.svc_set(Some(new_bucket_target_sys(background, state)));
    metadata.delete_errors.lock().insert(BUCKET_TARGETS_FILE.into(), InsufficientWriteQuorum::default().into());

    let error = Adapter.delete_bucket_replication(request).await.unwrap_err();

    assert_eq!(error.code(), from_code(ERR_SLOW_DOWN_WRITE).code());
    assert_eq!(error.status_code(), Some(StatusCode::SERVICE_UNAVAILABLE));
    assert_eq!(
        *metadata.written.lock(),
        [(BUCKET.to_owned(), BUCKET_REPLICATION_CONFIG.to_owned(), Vec::new())]
    );
    assert_eq!(
        *metadata.calls.lock(),
        [format!("delete {BUCKET} {BUCKET_REPLICATION_CONFIG}"), format!("delete {BUCKET} {BUCKET_TARGETS_FILE}")]
    );
}

#[tokio::test]
async fn get_replication_exposes_the_stored_destination_and_rule() {
    let config = replication::parse_config(&mut &XML[..]).unwrap();
    let (request, metadata) = request(
        "GetBucketReplication",
        Method::GET,
        GetBucketReplicationInput {
            bucket: BUCKET.into(),
            ..Default::default()
        },
        ScriptMetadata {
            replication: Some(config),
            ..Default::default()
        },
    );

    let config = Adapter
        .get_bucket_replication(request)
        .await
        .unwrap()
        .output
        .replication_configuration
        .unwrap();

    assert_eq!(config.rules.len(), 1);
    let rule = &config.rules[0];
    assert_eq!(rule.id.as_deref(), Some("archive"));
    assert_eq!(rule.destination.bucket, DESTINATION);
    assert_eq!(rule.status.as_str(), "Enabled");
    assert_eq!(*metadata.calls.lock(), ["get_replication_config"]);
}

#[test]
fn parsed_replication_rules_default_version_delete_replication_to_disabled() {
    let wire: ReplicationConfiguration = from_stored_xml(XML, &OURS).unwrap();

    let config = parsed(&wire).unwrap();

    assert_eq!(config.rules[0].delete_replication.status, replication::DISABLED);
    assert_eq!(
        config.rules[0].source_selection_criteria.replica_modifications.status,
        replication::ENABLED
    );
}

#[tokio::test]
async fn put_replication_refuses_an_unversioned_bucket_before_writing_configuration() {
    let (request, metadata) = request(
        "PutBucketReplication",
        Method::PUT,
        PutBucketReplicationInput::builder()
            .bucket(BUCKET.into())
            .replication_configuration(from_stored_xml(XML, &OURS).unwrap())
            .build()
            .unwrap(),
        ScriptMetadata::default(),
    );

    let error = Adapter.put_bucket_replication(request).await.unwrap_err();

    assert_eq!(error.code(), from_code(ERR_REPLICATION_NEEDS_VERSIONING_ERROR).code());
    assert_eq!(*metadata.calls.lock(), ["enabled"]);
    assert!(metadata.written.lock().is_empty());
}

#[tokio::test]
async fn bucket_configuration_cannot_be_deleted_while_site_replication_is_active() {
    let (request, metadata) = request(
        "DeleteBucketReplication",
        Method::DELETE,
        DeleteBucketReplicationInput {
            bucket: BUCKET.into(),
            ..Default::default()
        },
        ScriptMetadata::default(),
    );
    let state = Prepared::of(&request.extensions).state;
    install_site_replication(state);
    *site_replication_system(&state.repl).enabled.write() = true;

    let error = Adapter.delete_bucket_replication(request).await.unwrap_err();

    assert_eq!(error.code(), from_code(ERR_REPLICATION_DENY_EDIT_ERROR).code());
    assert!(metadata.calls.lock().is_empty());
    assert!(metadata.written.lock().is_empty());
}

struct TargetProbe {
    status: StatusCode,
    paths: parking_lot::Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl RoundTripper for TargetProbe {
    async fn round_trip_streaming(&self, request: Request<ReqBody>) -> anyhow::Result<Response<ReqBody>> {
        assert_eq!(request.method(), Method::HEAD);
        self.paths.lock().push(request.uri().path().trim_end_matches('/').to_string());
        Ok(Response::builder().status(self.status).body(full_body(Bytes::new()))?)
    }
}

fn install_target(state: &'static AppState, transport: Arc<TargetProbe>) {
    let background = Ctx::background().child();
    background.cancel();
    state.repl.bucket_monitor.svc_set(Some(s3lite_kernel::internal::bucket::bandwidth::new_monitor(background.to_token(), 1)));
    let registry = new_bucket_target_sys(background, state);
    let transport: Arc<dyn RoundTripper> = transport;
    let client = client::new(ENDPOINT, client::Options {
        creds: client::credentials::new_static_v4("replication-test", "replication-secret", ""),
        region: "us-east-1".into(), transport: Some(transport), ..Default::default()
    }).unwrap();
    registry.targets_map.lock().insert(BUCKET.into(), vec![BucketTarget {
        source_bucket: BUCKET.into(), target_bucket: "replica-records".into(), endpoint: ENDPOINT.into(),
        arn: TARGET_ARN.into(), ..Default::default()
    }]);
    registry.arn_remotes_map.lock().entry(TARGET_ARN.into()).or_default().client = Some(Arc::new(TargetClient {
        client, health_check_duration: std::time::Duration::from_secs(30), bucket: "replica-records".into(),
        replicate_sync: false, storage_class: String::new(), disable_proxy: false,
        arn: TARGET_ARN.into(), reset_id: String::new(), endpoint: ENDPOINT.into(), secure: false,
    }));
    state.repl.bucket_target_sys.svc_set(Some(registry));
}

fn put_config() -> PutBucketReplicationInput {
    let xml = format!("<ReplicationConfiguration><Role>{TARGET_ARN}</Role><Rule><ID>archive</ID>\
        <Priority>1</Priority><Status>Enabled</Status><Filter><Prefix>archive/</Prefix></Filter>\
        <Destination><Bucket>{TARGET_ARN}</Bucket></Destination><DeleteMarkerReplication><Status>Disabled</Status>\
        </DeleteMarkerReplication></Rule></ReplicationConfiguration>");
    PutBucketReplicationInput::builder().bucket(BUCKET.into())
        .replication_configuration(from_stored_xml(xml.as_bytes(), &OURS).unwrap()).build().unwrap()
}

fn versioned() -> ScriptMetadata {
    ScriptMetadata {
        versioning: Some(versioning::Versioning { status: versioning::ENABLED.into(), ..Default::default() }),
        ..Default::default()
    }
}

fn site_owner<T>(request: &mut S3Request<T>, key: &str) -> &'static AppState {
    let state = Prepared::of(&request.extensions).state;
    install_site_replication(state);
    *site_replication_system(&state.repl).enabled.write() = true;
    state.iam.active_cred.write().access_key = "site-administrator".into();
    request.extensions.insert(Caller {
        cred: Credentials { access_key: key.into(), ..Default::default() },
        owner: key == "site-administrator",
    });
    state
}

#[tokio::test]
async fn the_site_administrator_can_store_rules_with_a_reachable_replication_bucket() {
    let (mut request, metadata) = request("PutBucketReplication", Method::PUT, put_config(), versioned());
    let state = site_owner(&mut request, "site-administrator");
    let probe = Arc::new(TargetProbe { status: StatusCode::OK, paths: Default::default() });
    install_target(state, probe.clone());

    Adapter.put_bucket_replication(request).await.unwrap();

    assert_eq!(*probe.paths.lock(), ["/replica-records"]);
    let writes = metadata.written.lock();
    let [(bucket, file, bytes)] = writes.as_slice() else { panic!("expected one configuration write") };
    assert_eq!(bucket, BUCKET);
    assert_eq!(file, BUCKET_REPLICATION_CONFIG);
    let config = replication::parse_config(&mut bytes.as_slice()).unwrap();
    assert_eq!(config.role_arn, TARGET_ARN);
    assert_eq!(config.rules[0].prefix(), "archive/");
}

#[tokio::test]
async fn a_bucket_administrator_cannot_replace_site_replication_rules() {
    let (mut request, metadata) = request("PutBucketReplication", Method::PUT, put_config(), versioned());
    site_owner(&mut request, "bucket-administrator");

    let error = Adapter.put_bucket_replication(request).await.unwrap_err();

    assert_eq!(error.code(), from_code(ERR_REPLICATION_DENY_EDIT_ERROR).code());
    assert!(metadata.calls.lock().is_empty());
    assert!(metadata.written.lock().is_empty());
}

#[tokio::test]
async fn configuration_for_a_missing_destination_is_rejected_before_persistence() {
    use s3lite_types::reloc::api_errors::ERR_REMOTE_DESTINATION_NOT_FOUND_ERROR;
    let (request, metadata) = request("PutBucketReplication", Method::PUT, put_config(), versioned());
    let state = Prepared::of(&request.extensions).state;
    let probe = Arc::new(TargetProbe { status: StatusCode::NOT_FOUND, paths: Default::default() });
    install_target(state, probe.clone());

    let error = Adapter.put_bucket_replication(request).await.unwrap_err();

    assert_eq!(error.code(), from_code(ERR_REMOTE_DESTINATION_NOT_FOUND_ERROR).code());
    assert_eq!(*probe.paths.lock(), ["/replica-records"]);
    assert!(metadata.written.lock().is_empty());
}

#[tokio::test]
async fn duplicate_replication_priorities_are_rejected_before_writing_configuration() {
    let mut input = put_config();
    let mut rule = input.replication_configuration.rules[0].clone();
    rule.id = Some("reports".into());
    input.replication_configuration.rules.push(rule);
    let (request, metadata) = request("PutBucketReplication", Method::PUT, input, versioned());
    let state = Prepared::of(&request.extensions).state;
    let probe = Arc::new(TargetProbe { status: StatusCode::OK, paths: Default::default() });
    install_target(state, probe.clone());

    let error = Adapter.put_bucket_replication(request).await.unwrap_err();

    assert_eq!(error.status_code(), Some(StatusCode::BAD_REQUEST), "{error}");
    assert_eq!(error.code(), &s3s::S3ErrorCode::MalformedXML, "{error}");
    assert!(error.message().unwrap().contains("duplicate priority"), "{error}");
    assert!(!probe.paths.lock().is_empty());
    assert!(metadata.written.lock().is_empty());
}

#[tokio::test]
async fn removing_replication_configuration_also_removes_registered_targets() {
    let input = DeleteBucketReplicationInput { bucket: BUCKET.into(), ..Default::default() };
    let (request, metadata) = request("DeleteBucketReplication", Method::DELETE, input, ScriptMetadata {
        replication_missing: true, ..Default::default()
    });
    let state = Prepared::of(&request.extensions).state;
    let probe = Arc::new(TargetProbe { status: StatusCode::OK, paths: Default::default() });
    install_target(state, probe.clone());

    Adapter.delete_bucket_replication(request).await.unwrap();

    assert_eq!(*metadata.written.lock(), [
        (BUCKET.into(), BUCKET_REPLICATION_CONFIG.into(), vec![]),
        (BUCKET.into(), BUCKET_TARGETS_FILE.into(), vec![]),
    ]);
    assert!(state.repl.bucket_target_sys.list_bucket_targets(&Ctx::background(), BUCKET).unwrap().empty());
    assert!(probe.paths.lock().is_empty());
}

#[tokio::test]
async fn get_replication_reports_an_unconfigured_bucket() {
    let input = GetBucketReplicationInput { bucket: BUCKET.into(), ..Default::default() };
    let (request, metadata) = request("GetBucketReplication", Method::GET, input, ScriptMetadata {
        replication_missing: true,
        ..Default::default()
    });

    let error = Adapter.get_bucket_replication(request).await.unwrap_err();

    assert_eq!(error.code().as_str(), "ReplicationConfigurationNotFoundError");
    assert_eq!(*metadata.calls.lock(), ["get_replication_config"]);
}

#[tokio::test]
async fn bucket_replication_operations_refuse_a_missing_bucket_before_using_its_configuration() {
    fn missing<T>(api: &str, method: Method, input: T) -> (S3Request<T>, Arc<ScriptMetadata>) {
        use s3lite_types::cmd::BucketNotFound;
        let (request, _, metadata) = request_with_metadata(
            api, (BUCKET, ""), method, "/records?replication", headers(&[]), input,
            ScriptedObjects {
                bucket_info_error: parking_lot::Mutex::new(Some(BucketNotFound { bucket: BUCKET.into(), ..Default::default() }.into())),
                ..Default::default()
            },
            ScriptPolicy::default(), ScriptMetadata::default(),
        );
        (request, metadata)
    }

    let (put, put_metadata) = missing("PutBucketReplication", Method::PUT, put_config());
    let (get, get_metadata) = missing(
        "GetBucketReplication", Method::GET,
        GetBucketReplicationInput { bucket: BUCKET.into(), ..Default::default() },
    );
    let (delete, delete_metadata) = missing(
        "DeleteBucketReplication", Method::DELETE,
        DeleteBucketReplicationInput { bucket: BUCKET.into(), ..Default::default() },
    );

    let put_error = Adapter.put_bucket_replication(put).await.unwrap_err();
    let get_error = Adapter.get_bucket_replication(get).await.unwrap_err();
    let delete_error = Adapter.delete_bucket_replication(delete).await.unwrap_err();

    for (error, metadata) in [(put_error, put_metadata), (get_error, get_metadata), (delete_error, delete_metadata)] {
        assert_eq!(error.code(), &s3s::S3ErrorCode::NoSuchBucket);
        assert!(metadata.calls.lock().is_empty());
        assert!(metadata.written.lock().is_empty());
    }
}

#[tokio::test]
async fn oversized_replication_xml_is_rejected_before_probing_destinations() {
    let mut input = put_config();
    input.replication_configuration.rules[0].id = Some("long-id".repeat(300_000));
    let (request, metadata) = request("PutBucketReplication", Method::PUT, input, versioned());
    let state = Prepared::of(&request.extensions).state;
    let probe = Arc::new(TargetProbe { status: StatusCode::OK, paths: Default::default() });
    install_target(state, probe.clone());

    let error = Adapter.put_bucket_replication(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::MalformedXML);
    assert_eq!(*metadata.calls.lock(), ["enabled"]);
    assert!(metadata.written.lock().is_empty());
    assert!(probe.paths.lock().is_empty());
}

#[tokio::test]
async fn replication_metadata_write_failures_are_returned_and_keep_the_target_registered() {
    let script = || ScriptMetadata {
        write_fail: Some("metadata write quorum unavailable".into()),
        ..versioned()
    };
    let (put, metadata) = request("PutBucketReplication", Method::PUT, put_config(), script());
    let state = Prepared::of(&put.extensions).state;
    let probe = Arc::new(TargetProbe { status: StatusCode::OK, paths: Default::default() });
    install_target(state, probe.clone());

    let error = Adapter.put_bucket_replication(put).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::InternalError);
    assert_eq!(*probe.paths.lock(), ["/replica-records"]);
    assert!(metadata.written.lock().is_empty());

    let input = DeleteBucketReplicationInput { bucket: BUCKET.into(), ..Default::default() };
    let (delete, metadata) = request("DeleteBucketReplication", Method::DELETE, input, script());
    let state = Prepared::of(&delete.extensions).state;
    install_target(state, probe);

    let error = Adapter.delete_bucket_replication(delete).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::InternalError);
    assert!(metadata.written.lock().is_empty());
    let targets = state.repl.bucket_target_sys.list_bucket_targets(&Ctx::background(), BUCKET).unwrap();
    assert_eq!(targets.targets[0].arn, TARGET_ARN);
}
