use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, request_with_metadata};
use crate::errors::from_code;
use crate::s3::Adapter;
use bytes::Bytes;
use http::{HeaderMap, Method};
use s3lite_services::cmd::{new_bucket_sse_config_sys, new_tier_config_mgr};
use s3lite_types::cmd::{NewMultipartUploadResult, ObjectInfo};
use s3lite_types::reloc::api_errors::ERR_INVALID_STORAGE_CLASS;
use s3s::S3;
use s3s::S3Request;
use s3s::dto::{CreateMultipartUploadInput, PutObjectInput, StreamingBlob};
use std::sync::Arc;

fn request<T>(api: &str, method: Method, uri: &str, input: T) -> (S3Request<T>, Arc<ScriptedObjects>) {
    let objects = ScriptedObjects {
        new_upload: NewMultipartUploadResult { upload_id: "archive-upload".into(), ..Default::default() },
        written: ObjectInfo { bucket: "records".into(), name: "archive".into(), ..Default::default() },
        ..Default::default()
    };
    let (request, objects, _) = request_with_metadata(
        api, ("records", "archive"), method, uri, HeaderMap::new(), input, objects,
        ScriptPolicy::default(),
        ScriptMetadata { object_lock_retention: Some(Default::default()), ..Default::default() },
    );
    let state = Prepared::of(&request.extensions).state;
    let encryption = new_bucket_sse_config_sys(&state.buckets.bucket_metadata_sys);
    state.buckets.bucket_sse_config_sys.svc_set(Some(Arc::new(*encryption)));
    state.tiers.tier_config_mgr.svc_set(Some(Arc::new(new_tier_config_mgr(&state.repl, state.host_ports()))));
    (request, objects)
}

#[tokio::test]
async fn a_put_refuses_an_invalid_query_storage_class_before_writing() {
    let contents = Bytes::from_static(b"archived record");
    let (request, objects) = request(
        "PutObject", Method::PUT, "/records/archive?x-amz-storage-class=INVALID",
        PutObjectInput {
            bucket: "records".into(), key: "archive".into(),
            content_length: Some(contents.len() as i64), body: Some(StreamingBlob::from_bytes(contents)),
            ..Default::default()
        },
    );

    let error = Adapter.put_object(request).await.unwrap_err();

    assert_eq!(error.code(), from_code(ERR_INVALID_STORAGE_CLASS).code());
    assert!(objects.asked().is_empty());
}

#[tokio::test]
async fn multipart_creation_refuses_an_invalid_query_storage_class_before_writing() {
    let (request, objects) = request(
        "CreateMultipartUpload", Method::POST, "/records/archive?uploads&x-amz-storage-class=INVALID",
        CreateMultipartUploadInput { bucket: "records".into(), key: "archive".into(), ..Default::default() },
    );

    let error = Adapter.create_multipart_upload(request).await.unwrap_err();

    assert_eq!(error.code(), from_code(ERR_INVALID_STORAGE_CLASS).code());
    assert!(objects.asked().is_empty());
}
