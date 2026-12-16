use super::*;

pub(super) const BUCKET: &str = "records";
const DESTINATION: &str = "arn:aws:s3:::replica-records";
pub(super) const TARGET_ARN: &str = "arn:s3lite:replication:us-east-1:records-peer:replica-records";
pub(super) const ENDPOINT: &str = "127.0.0.1:9100";
const XML: &[u8] = b"<ReplicationConfiguration><Role>arn:aws:iam::123456789012:role/replicate</Role><Rule>\
    <ID>archive</ID><Priority>1</Priority><Status>Enabled</Status><Filter><Prefix>archive/</Prefix></Filter>\
    <Destination><Bucket>arn:aws:s3:::replica-records</Bucket></Destination>\
    <DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication></Rule></ReplicationConfiguration>";

pub(super) fn request<T>(api: &str, method: Method, input: T, script: ScriptMetadata) -> (S3Request<T>, Arc<ScriptMetadata>) {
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
    let registry = new_bucket_target_sys(background, state);
    registry.targets_map.lock().insert(BUCKET.into(), Vec::new());
    state.repl.bucket_target_sys.svc_set(Some(registry));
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
