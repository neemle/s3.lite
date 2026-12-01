use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, headers, request_with_metadata};
use crate::s3::Adapter;
use bytes::Bytes;
use s3lite_services::cmd::{AppState, new_bucket_sse_config_sys, new_tier_config_mgr};
use s3lite_services::internal::bucket::encryption::parse_bucket_sse_config;
use s3lite_services::internal::crypto::Type as _;
use s3lite_services::internal::{crypto, http as xhttp, kms};
use s3lite_types::cmd::ObjectInfo;
use s3s::dto::{CopyObjectInput, CopySource, CreateMultipartUploadInput, PutObjectInput, StreamingBlob};
use s3s::{S3, S3ErrorCode, S3Request};
use std::sync::Arc;

const PAYLOAD: &[u8] = b"quarterly figures";

fn wire_bucket_encryption<T>(request: &S3Request<T>) -> &'static AppState {
    let state = Prepared::of(&request.extensions).state;
    let encryption = new_bucket_sse_config_sys(&state.buckets.bucket_metadata_sys);
    state.buckets.bucket_sse_config_sys.svc_set(Some(Arc::new(*encryption)));
    state
}

fn unreadable_bucket_encryption() -> ScriptMetadata {
    ScriptMetadata {
        sse_read_error: Some("stored bucket encryption could not be read".into()),
        ..Default::default()
    }
}

fn put_request(mut metadata: ScriptMetadata) -> (S3Request<PutObjectInput>, Arc<ScriptedObjects>, Arc<ScriptMetadata>) {
    metadata.object_lock_retention = Some(Default::default());
    let (request, objects, metadata) = request_with_metadata(
        "PutObject",
        ("records", "quarterly"),
        http::Method::PUT,
        "/records/quarterly",
        headers(&[("content-length", &PAYLOAD.len().to_string())]),
        PutObjectInput {
            bucket: "records".into(),
            key: "quarterly".into(),
            content_length: Some(PAYLOAD.len() as i64),
            body: Some(StreamingBlob::from_bytes(Bytes::from_static(PAYLOAD))),
            ..Default::default()
        },
        ScriptedObjects {
            written: ObjectInfo { bucket: "records".into(), name: "quarterly".into(), ..Default::default() },
            ..Default::default()
        },
        ScriptPolicy::default(),
        metadata,
    );
    let state = wire_bucket_encryption(&request);
    state.tiers.tier_config_mgr.svc_set(Some(Arc::new(new_tier_config_mgr(&state.repl, state.host_ports()))));
    (request, objects, metadata)
}

#[tokio::test]
async fn put_refuses_to_store_an_object_when_bucket_encryption_is_unreadable() {
    let (request, objects, metadata) = put_request(unreadable_bucket_encryption());

    let result = Adapter.put_object(request).await;

    assert!(metadata.calls.lock().iter().any(|call| call == "get_sse_config"));
    assert!(objects.put_writes.lock().is_empty(), "the write must stop before object storage");
    assert_eq!(result.unwrap_err().code(), &S3ErrorCode::InternalError);
}

#[tokio::test]
async fn copy_stops_before_opening_the_source_when_bucket_encryption_is_unreadable() {
    let input = CopyObjectInput::builder()
        .bucket("records".into())
        .key("quarterly".into())
        .copy_source(CopySource::Bucket { bucket: "records".into(), key: "source".into(), version_id: None })
        .build()
        .unwrap();
    let (request, objects, metadata) = request_with_metadata(
        "CopyObject",
        ("records", "quarterly"),
        http::Method::PUT,
        "/records/quarterly",
        headers(&[("x-amz-copy-source", "/records/source")]),
        input,
        ScriptedObjects::default(),
        ScriptPolicy::default(),
        unreadable_bucket_encryption(),
    );
    wire_bucket_encryption(&request);

    let error = Adapter.copy_object(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::InternalError);
    assert!(metadata.calls.lock().iter().any(|call| call == "get_sse_config"));
    assert!(objects.asked().is_empty());
}

#[tokio::test]
async fn multipart_initiation_stops_before_allocating_an_upload_when_bucket_encryption_is_unreadable() {
    let (request, objects, metadata) = request_with_metadata(
        "CreateMultipartUpload",
        ("records", "quarterly"),
        http::Method::POST,
        "/records/quarterly?uploads",
        headers(&[]),
        CreateMultipartUploadInput { bucket: "records".into(), key: "quarterly".into(), ..Default::default() },
        ScriptedObjects::default(),
        ScriptPolicy::default(),
        unreadable_bucket_encryption(),
    );
    wire_bucket_encryption(&request);

    let error = Adapter.create_multipart_upload(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::InternalError);
    assert!(metadata.calls.lock().iter().any(|call| call == "get_sse_config"));
    assert!(objects.asked().is_empty());
}

#[tokio::test]
async fn put_applies_the_stored_bucket_encryption_to_a_request_without_encryption_headers() {
    let document = b"<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault>\
        <SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule>\
        </ServerSideEncryptionConfiguration>";
    let config = parse_bucket_sse_config(document.as_slice()).unwrap();
    let (request, objects, _) = put_request(ScriptMetadata { sse: Some(config), ..Default::default() });
    let state = Prepared::of(&request.extensions).state;
    state.cells.cfg.kms.svc_set(Some(Arc::from(kms::new_builtin("archive-key", &[7; 32]).unwrap())));

    let response = Adapter.put_object(request).await.unwrap();

    assert_eq!(response.headers[xhttp::AMZ_SERVER_SIDE_ENCRYPTION], "AES256");
    let writes = objects.put_writes.lock();
    let [write] = writes.as_slice() else { panic!("expected one stored object") };
    assert!(crypto::S3.is_encrypted(&write.options.user_defined));
    assert_ne!(write.bytes, PAYLOAD);
}
