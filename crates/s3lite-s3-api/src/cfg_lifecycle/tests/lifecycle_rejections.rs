use super::*;

pub(super) const EXPIRY: &[u8] = b"<LifecycleConfiguration><Rule><ID>logs</ID><Status>Enabled</Status>\
    <Filter><Prefix>logs/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>";
pub(super) const MARKER_EXPIRY: &[u8] = b"<LifecycleConfiguration><Rule><ID>logs</ID><Status>Enabled</Status>\
    <Filter><Prefix>logs/</Prefix></Filter><DelMarkerExpiration><Days>7</Days></DelMarkerExpiration></Rule></LifecycleConfiguration>";

pub(super) fn lifecycle_put(
    body: &'static [u8],
    previous: &[u8],
) -> (S3Request<PutBucketLifecycleConfigurationInput>, Arc<ScriptMetadata>) {
    configured_lifecycle_put(
        body,
        ScriptMetadata {
            lifecycle_on_disk: Some(previous.to_vec()),
            object_lock_retention: Some(Retention::default()),
            ..Default::default()
        },
    )
}

pub(super) fn configured_lifecycle_put(
    body: &'static [u8],
    metadata: ScriptMetadata,
) -> (S3Request<PutBucketLifecycleConfigurationInput>, Arc<ScriptMetadata>) {
    let input = PutBucketLifecycleConfigurationInput {
        bucket: "bucket".into(),
        lifecycle_configuration: Some(from_stored_xml(body, &[]).unwrap()),
        ..Default::default()
    };
    let digest = STANDARD.encode(Md5::digest(body));
    let layer = ScriptedObjects {
        bucket: Some(BucketInfo::default()),
        ..Default::default()
    };
    let (mut request, _, metadata) = request_with_metadata(
        "PutBucketLifecycleConfiguration",
        ("bucket", ""),
        http::Method::PUT,
        "/bucket?lifecycle",
        headers(&[("content-md5", &digest)]),
        input,
        layer,
        ScriptPolicy::default(),
        metadata,
    );
    request.extensions.insert(RawBody(Bytes::from_static(body)));
    (request, metadata)
}

#[tokio::test]
async fn lifecycle_rejects_a_rule_without_an_action_and_preserves_the_stored_document() {
    const NO_ACTION: &[u8] = b"<LifecycleConfiguration><Rule><ID>logs</ID><Status>Enabled</Status>\
        <Filter><Prefix>logs/</Prefix></Filter></Rule></LifecycleConfiguration>";
    let (request, metadata) = lifecycle_put(NO_ACTION, EXPIRY);

    let error = Adapter.put_bucket_lifecycle_configuration(request).await.unwrap_err();

    assert!(error.status_code().unwrap().is_client_error());
    assert!(!metadata.calls.lock().iter().any(|call| call == "get_config_from_disk"));
    assert!(metadata.written.lock().is_empty());
}

#[tokio::test]
async fn lifecycle_rejects_negative_expiration_days_before_changing_the_document() {
    const NEGATIVE_DAYS: &[u8] = b"<LifecycleConfiguration><Rule><ID>logs</ID><Status>Enabled</Status>\
        <Filter><Prefix>logs/</Prefix></Filter><Expiration><Days>-1</Days></Expiration></Rule></LifecycleConfiguration>";
    let (request, metadata) = lifecycle_put(NEGATIVE_DAYS, EXPIRY);

    let error = Adapter.put_bucket_lifecycle_configuration(request).await.unwrap_err();

    assert_eq!(error.status_code(), Some(http::StatusCode::BAD_REQUEST));
    assert!(error.message().is_some_and(|message| message.contains("Days")), "{error:?}");
    assert!(!metadata.calls.lock().iter().any(|call| call == "get_config_from_disk"));
    assert!(metadata.written.lock().is_empty());
}

#[tokio::test]
async fn updating_lifecycle_reports_an_unreadable_previous_document() {
    let (request, metadata) = lifecycle_put(EXPIRY, b"<LifecycleConfiguration><Rule>");

    let error = Adapter.put_bucket_lifecycle_configuration(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::InternalError);
    assert!(metadata.calls.lock().iter().any(|call| call == "get_config_from_disk"));
    assert!(metadata.written.lock().is_empty());
}

#[tokio::test]
async fn lifecycle_replacement_preserves_configuration_when_bucket_metadata_cannot_be_read() {
    for can_read_lock in [false, true] {
        let (request, metadata) = configured_lifecycle_put(
            EXPIRY,
            ScriptMetadata {
                fail: Some("bucket metadata read quorum unavailable".into()),
                ..Default::default()
            },
        );
        if can_read_lock {
            let state = Prepared::of(&request.extensions).state;
            state
                .buckets
                .bucket_object_lock_sys
                .svc_set(Some(Arc::new(ScriptMetadata {
                    object_lock_retention: Some(Retention::default()),
                    ..Default::default()
                })));
        }

        let error = Adapter.put_bucket_lifecycle_configuration(request).await.unwrap_err();

        assert_eq!(error.code(), &s3s::S3ErrorCode::InternalError);
        assert!(metadata.written.lock().is_empty());
        assert_eq!(
            metadata.calls.lock().iter().any(|call| call == "get_config_from_disk"),
            can_read_lock
        );
    }
}

#[tokio::test]
async fn get_lifecycle_reports_failure_to_read_the_document_for_an_existing_bucket() {
    let (request, objects, metadata) = request_with_metadata(
        "GetBucketLifecycleConfiguration",
        ("bucket", ""),
        http::Method::GET,
        "/bucket?lifecycle",
        headers(&[]),
        GetBucketLifecycleConfigurationInput {
            bucket: "bucket".into(),
            ..Default::default()
        },
        ScriptedObjects {
            bucket: Some(BucketInfo::default()),
            ..Default::default()
        },
        ScriptPolicy::default(),
        ScriptMetadata {
            fail: Some("bucket metadata read quorum unavailable".into()),
            ..Default::default()
        },
    );

    let error = Adapter.get_bucket_lifecycle_configuration(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::InternalError);
    assert_eq!(objects.asked(), ["get_bucket_info bucket"]);
    assert_eq!(*metadata.calls.lock(), ["get_lifecycle_config"]);
}
