use super::*;
use crate::cfg_digest::RawBody;
use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, headers, request_with_metadata};
use crate::s3::Adapter;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use bytes::Bytes;
use md5::{Digest as _, Md5};
use s3lite_services::cmd::new_tier_config_mgr;
use s3lite_services::internal::bucket::object::lock::Retention;
use s3lite_types::cmd::BucketInfo;
use s3s::S3 as _;
use std::sync::Arc;

const EXPIRY: &[u8] = b"<LifecycleConfiguration><Rule><ID>logs</ID><Status>Enabled</Status>\
    <Filter><Prefix>logs/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>";
const MARKER_EXPIRY: &[u8] = b"<LifecycleConfiguration><Rule><ID>logs</ID><Status>Enabled</Status>\
    <Filter><Prefix>logs/</Prefix></Filter><DelMarkerExpiration><Days>7</Days></DelMarkerExpiration></Rule></LifecycleConfiguration>";

fn lifecycle_put(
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

fn configured_lifecycle_put(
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

fn written_configuration(metadata: &ScriptMetadata) -> Lifecycle {
    let written = metadata.written.lock();
    let [(bucket, file, xml)] = written.as_slice() else {
        panic!("expected a single lifecycle write");
    };
    assert_eq!(bucket, "bucket");
    assert_eq!(file, BUCKET_LIFECYCLE_CONFIG);
    Lifecycle::unmarshal_xml_bytes(xml).unwrap()
}

#[tokio::test]
async fn get_preserves_the_configured_delete_marker_and_all_versions_expiration() {
    let xml = b"<LifecycleConfiguration>\
        <Rule><ID>old-markers</ID><Status>Enabled</Status><Filter><Prefix>archive/</Prefix></Filter>\
        <DelMarkerExpiration><Days>7</Days></DelMarkerExpiration></Rule>\
        <Rule><ID>old-versions</ID><Status>Enabled</Status><Filter><Prefix>logs/</Prefix></Filter>\
        <Expiration><Days>30</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration></Rule>\
        <ExpiryUpdatedAt>2026-11-30T08:00:00Z</ExpiryUpdatedAt></LifecycleConfiguration>";
    let stored = Lifecycle::unmarshal_xml_bytes(xml).unwrap();
    stored.ensure_valid(&Retention::default()).unwrap();
    let input = GetBucketLifecycleConfigurationInput {
        bucket: "bucket".into(),
        ..Default::default()
    };
    let layer = ScriptedObjects {
        bucket: Some(BucketInfo::default()),
        ..Default::default()
    };
    let metadata = ScriptMetadata {
        lifecycle: Some(stored),
        ..Default::default()
    };
    let (request, _, _) = request_with_metadata(
        "GetBucketLifecycleConfiguration",
        ("bucket", ""),
        http::Method::GET,
        "/bucket?lifecycle",
        headers(&[]),
        input,
        layer,
        ScriptPolicy::default(),
        metadata,
    );

    let rules = get_bucket_lifecycle_configuration(request)
        .await
        .unwrap()
        .output
        .rules
        .unwrap();

    assert_eq!(rules.len(), 2);
    assert_eq!(rules[0].id.as_deref(), Some("old-markers"));
    assert_eq!(
        rules[0].del_marker_expiration.as_ref().and_then(|expiry| expiry.days),
        Some(7)
    );
    assert_eq!(rules[1].id.as_deref(), Some("old-versions"));
    let expiration = rules[1].expiration.as_ref().unwrap();
    assert_eq!(expiration.days, Some(30));
    assert_eq!(expiration.expired_object_all_versions, Some(true));
}

#[tokio::test]
async fn a_changed_lifecycle_document_is_rejected_before_reading_or_writing_rules() {
    let (mut request, metadata) = lifecycle_put(EXPIRY, &[]);
    let different_wire_format = [b"\n".as_slice(), EXPIRY].concat();
    request.extensions.insert(RawBody(Bytes::from(different_wire_format)));

    let error = Adapter.put_bucket_lifecycle_configuration(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::BadDigest);
    assert!(metadata.calls.lock().is_empty());
    assert!(metadata.written.lock().is_empty());
}

#[tokio::test]
async fn putting_object_expiry_stamps_the_configuration_for_the_scanner() {
    let (request, metadata) = lifecycle_put(EXPIRY, &[]);
    put_bucket_lifecycle_configuration(request).await.unwrap();

    let stored = written_configuration(&metadata);
    assert_eq!(stored.rules[0].expiration.days.0, 30);
    assert!(stored.expiry_updated_at.is_some());
}

#[tokio::test]
async fn removing_object_expiry_stamps_the_replacement_rule_for_the_scanner() {
    let (request, metadata) = lifecycle_put(MARKER_EXPIRY, EXPIRY);
    put_bucket_lifecycle_configuration(request).await.unwrap();

    let stored = written_configuration(&metadata);
    assert_eq!(stored.rules[0].del_marker_expiration.days, 7);
    assert!(!stored.has_expiry());
    assert!(stored.expiry_updated_at.is_some());
}

#[tokio::test]
async fn marker_expiration_does_not_stamp_an_object_expiration_change() {
    for previous in [&[][..], MARKER_EXPIRY] {
        let (request, metadata) = lifecycle_put(MARKER_EXPIRY, previous);

        Adapter.put_bucket_lifecycle_configuration(request).await.unwrap();

        let stored = written_configuration(&metadata);
        assert_eq!(stored.rules[0].del_marker_expiration.days, 7);
        assert!(stored.expiry_updated_at.is_none());
    }
}

#[tokio::test]
async fn a_transition_to_an_unregistered_tier_is_rejected_without_storing_rules() {
    const XML: &[u8] = b"<LifecycleConfiguration><Rule><ID>archive</ID><Status>Enabled</Status>\
        <Filter><Prefix>logs/</Prefix></Filter><Transition><Days>30</Days><StorageClass>COLD</StorageClass>\
        </Transition></Rule></LifecycleConfiguration>";
    let (request, metadata) = lifecycle_put(XML, &[]);
    let state = Prepared::of(&request.extensions).state;
    state
        .tiers
        .tier_config_mgr
        .svc_set(Some(Arc::new(new_tier_config_mgr(&state.repl, state.host_ports()))));

    let error = Adapter.put_bucket_lifecycle_configuration(request).await.unwrap_err();

    assert_eq!(error.code().as_str(), "InvalidStorageClass");
    assert!(metadata.written.lock().is_empty());
}

#[tokio::test]
async fn a_lifecycle_update_that_cannot_be_written_returns_the_metadata_error() {
    let (request, metadata) = configured_lifecycle_put(
        EXPIRY,
        ScriptMetadata {
            lifecycle_on_disk: Some(Vec::new()),
            object_lock_retention: Some(Retention::default()),
            write_fail: Some("metadata quorum unavailable".into()),
            ..Default::default()
        },
    );

    let error = Adapter.put_bucket_lifecycle_configuration(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::InternalError);
    assert!(metadata.written.lock().is_empty());
}

#[tokio::test]
async fn a_lifecycle_put_requires_a_document_before_loading_the_bucket_metadata() {
    let (mut request, metadata) = lifecycle_put(EXPIRY, &[]);
    request.input.lifecycle_configuration = None;
    request.extensions.remove::<RawBody>();

    let error = Adapter.put_bucket_lifecycle_configuration(request).await.unwrap_err();

    assert_eq!(error.code(), &s3s::S3ErrorCode::MalformedXML);
    assert!(metadata.calls.lock().is_empty());
    assert!(metadata.written.lock().is_empty());
}

#[tokio::test]
async fn deleting_lifecycle_removes_its_configuration_from_bucket_metadata() {
    let input = DeleteBucketLifecycleInput {
        bucket: "bucket".into(),
        ..Default::default()
    };
    let layer = ScriptedObjects {
        bucket: Some(BucketInfo::default()),
        ..Default::default()
    };
    let (request, objects, metadata) = request_with_metadata(
        "DeleteBucketLifecycle",
        ("bucket", ""),
        http::Method::DELETE,
        "/bucket?lifecycle",
        headers(&[]),
        input,
        layer,
        ScriptPolicy::default(),
        ScriptMetadata::default(),
    );
    delete_bucket_lifecycle(request).await.unwrap();

    assert_eq!(objects.asked(), ["get_bucket_info bucket"]);
    assert_eq!(
        *metadata.written.lock(),
        [("bucket".to_owned(), BUCKET_LIFECYCLE_CONFIG.to_owned(), Vec::new())]
    );
}

#[tokio::test]
async fn the_adapter_round_trips_noncurrent_version_expiration_and_reports_a_failed_removal() {
    const XML: &[u8] = b"<LifecycleConfiguration><Rule><ID>old-revisions</ID><Status>Enabled</Status>\
        <Filter><Prefix>records/</Prefix></Filter><NoncurrentVersionExpiration><NoncurrentDays>90</NoncurrentDays>\
        </NoncurrentVersionExpiration></Rule></LifecycleConfiguration>";
    let (put, metadata) = lifecycle_put(XML, &[]);
    Adapter.put_bucket_lifecycle_configuration(put).await.unwrap();
    let config = written_configuration(&metadata);
    let layer = || ScriptedObjects {
        bucket: Some(BucketInfo::default()),
        ..Default::default()
    };
    let (get, _, _) = request_with_metadata(
        "GetBucketLifecycleConfiguration",
        ("bucket", ""),
        http::Method::GET,
        "/bucket?lifecycle",
        headers(&[]),
        GetBucketLifecycleConfigurationInput {
            bucket: "bucket".into(),
            ..Default::default()
        },
        layer(),
        ScriptPolicy::default(),
        ScriptMetadata {
            lifecycle: Some(config.clone()),
            ..Default::default()
        },
    );

    let output = Adapter.get_bucket_lifecycle_configuration(get).await.unwrap().output;

    let rules = output.rules.unwrap();
    let [rule] = rules.as_slice() else {
        panic!("expected one lifecycle rule")
    };
    assert_eq!(rule.id.as_deref(), Some("old-revisions"));
    assert_eq!(
        rule.noncurrent_version_expiration
            .as_ref()
            .and_then(|expiry| expiry.noncurrent_days),
        Some(90)
    );

    let (delete, _, metadata) = request_with_metadata(
        "DeleteBucketLifecycle",
        ("bucket", ""),
        http::Method::DELETE,
        "/bucket?lifecycle",
        headers(&[]),
        DeleteBucketLifecycleInput {
            bucket: "bucket".into(),
            ..Default::default()
        },
        layer(),
        ScriptPolicy::default(),
        ScriptMetadata {
            lifecycle: Some(config),
            write_fail: Some("metadata quorum unavailable".into()),
            ..Default::default()
        },
    );

    assert_eq!(
        Adapter.delete_bucket_lifecycle(delete).await.unwrap_err().code(),
        &s3s::S3ErrorCode::InternalError
    );
    assert!(metadata.written.lock().is_empty());
}
