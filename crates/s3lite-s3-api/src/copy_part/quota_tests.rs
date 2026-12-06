use super::*;
use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, StoredObject, headers, request_with_metadata};
use crate::s3::Adapter;
use bytes::Bytes;
use http::Method;
use s3lite_kernel::domain::kernel::cachevalue;
use s3lite_services::admin_types::{BucketQuota, HARD_QUOTA};
use s3lite_services::cmd::{AppState, new_bucket_quota_sys_over, new_bucket_sse_config_sys};
use s3lite_types::cmd::{BucketUsageInfo, DataUsageInfo};
use s3s::S3 as _;
use s3s::dto::{CopyObjectInput, CopySource, PutObjectInput, StreamingBlob, UploadPartInput};
use std::collections::HashMap;
use std::time::Duration;

async fn with_hard_quota(range: Option<&str>) -> Job {
    let input = UploadPartCopyInput::builder()
        .bucket("records".into())
        .key("archive".into())
        .copy_source(CopySource::Bucket {
            bucket: "records".into(),
            key: "source".into(),
            version_id: None,
        })
        .upload_id("upload-1".into())
        .part_number(1)
        .build()
        .unwrap();
    let mut request_headers = headers(&[("x-amz-copy-source", "/records/source")]);
    if let Some(range) = range {
        request_headers.insert("x-amz-copy-source-range", http::HeaderValue::from_str(range).unwrap());
    }
    let (request, _, _) = request_with_metadata(
        "UploadPartCopy",
        ("records", "archive"),
        Method::PUT,
        "/records/archive?uploadId=upload-1&partNumber=1",
        request_headers,
        input,
        ScriptedObjects::default(),
        ScriptPolicy::default(),
        hard_quota(),
    );
    let state = Prepared::of(&request.extensions).state;
    install_quota(state);
    Job::prepare(&request).await.unwrap()
}

fn hard_quota() -> ScriptMetadata {
    ScriptMetadata {
        quota: Some(BucketQuota {
            size: 10,
            type_: HARD_QUOTA,
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn install_quota(state: &'static AppState) {
    let usage = cachevalue::new();
    usage.init_once_async(
        Duration::from_secs(30),
        cachevalue::Opts::default(),
        Arc::new(|| {
            Box::pin(async {
                Ok(DataUsageInfo {
                    buckets_usage: HashMap::from([(
                        "records".into(),
                        BucketUsageInfo {
                            size: 2,
                            ..Default::default()
                        },
                    )]),
                    ..Default::default()
                })
            })
        }),
    );
    let quota = new_bucket_quota_sys_over(&state.buckets.bucket_metadata_sys, usage, &state.infra);
    state.buckets.bucket_quota_sys.svc_set(Some(Arc::new(quota)));
}

#[tokio::test]
async fn writes_that_exceed_the_destination_quota_stop_before_storing_content() {
    const PAYLOAD: &[u8] = b"archive 1";
    let key = ("records", "archive");
    let length = PAYLOAD.len() as i64;
    let body = || Some(StreamingBlob::from_bytes(Bytes::from_static(PAYLOAD)));
    let length_headers = || headers(&[("content-length", &length.to_string())]);
    let (put, objects, _) = request_with_metadata(
        "PutObject", key, Method::PUT, "/records/archive", length_headers(),
        PutObjectInput {
            bucket: key.0.into(), key: key.1.into(), content_length: Some(length), body: body(),
            ..Default::default()
        },
        ScriptedObjects::default(), ScriptPolicy::default(), hard_quota(),
    );
    install_quota(Prepared::of(&put.extensions).state);

    let error = Adapter.put_object(put).await.unwrap_err();

    assert_eq!(error.code().as_str(), "XS3liteAdminBucketQuotaExceeded");
    assert!(objects.asked().is_empty());
    assert!(objects.put_writes.lock().is_empty());

    let (part, objects, _) = request_with_metadata(
        "UploadPart", key, Method::PUT, "/records/archive?partNumber=1&uploadId=upload-1", length_headers(),
        UploadPartInput {
            bucket: key.0.into(), key: key.1.into(), upload_id: "upload-1".into(), part_number: 1,
            content_length: Some(length), body: body(), ..Default::default()
        },
        ScriptedObjects::default(), ScriptPolicy::default(), hard_quota(),
    );
    install_quota(Prepared::of(&part.extensions).state);

    let error = Adapter.upload_part(part).await.unwrap_err();

    assert_eq!(error.code().as_str(), "XS3liteAdminBucketQuotaExceeded");
    assert!(objects.asked().is_empty());

    let copy = CopyObjectInput::builder().bucket(key.0.into()).key(key.1.into())
        .copy_source(CopySource::Bucket { bucket: key.0.into(), key: "source".into(), version_id: None })
        .build().unwrap();
    let (copy, objects, _) = request_with_metadata(
        "CopyObject", key, Method::PUT, "/records/archive", headers(&[("x-amz-copy-source", "/records/source")]),
        copy,
        ScriptedObjects {
            stored_object: Some(StoredObject {
                info: ObjectInfo { bucket: key.0.into(), name: "source".into(), size: length, ..Default::default() },
                data: PAYLOAD.to_vec(),
            }),
            ..Default::default()
        },
        ScriptPolicy::default(), hard_quota(),
    );
    let state = Prepared::of(&copy.extensions).state;
    install_quota(state);
    state.buckets.bucket_sse_config_sys.svc_set(Some(Arc::new(*new_bucket_sse_config_sys(&state.buckets.bucket_metadata_sys))));

    let error = Adapter.copy_object(copy).await.unwrap_err();

    assert_eq!(error.code().as_str(), "XS3liteAdminBucketQuotaExceeded");
    assert_eq!(objects.asked(), ["lock_objects 2", "get_object_n_info records source"]);
    assert_eq!(*objects.locker.calls.lock(), ["unlock_objects"]);
    assert!(objects.copy_writes.lock().is_empty());
}

#[tokio::test]
async fn upload_part_copy_checks_quota_against_the_copied_range() {
    let source = ObjectInfo {
        size: 100,
        ..Default::default()
    };
    let fits = with_hard_quota(Some("bytes=2-6")).await;
    let too_large = with_hard_quota(Some("bytes=2-10")).await;

    let result = fits.span(&source).await.unwrap();
    assert_eq!((result.offset, result.length), (2, 5));
    let error = too_large
        .span(&source)
        .await
        .err()
        .expect("the part exceeds the remaining quota");
    assert_eq!(error.code().as_str(), "XS3liteAdminBucketQuotaExceeded");
}

#[tokio::test]
async fn upload_part_copy_rejects_negative_source_size_metadata_without_a_range() {
    let info = ObjectInfo { size: 12, actual_size: Some(-1), ..Default::default() };
    let job = with_hard_quota(None).await;

    let error = job.span(&info).await.err().expect("stored size cannot be negative");

    assert_eq!(error.code(), &s3s::S3ErrorCode::InternalError);
    assert_eq!(error.status_code(), Some(http::StatusCode::INTERNAL_SERVER_ERROR));
}

#[tokio::test]
async fn upload_part_copy_accepts_five_gib_and_refuses_a_part_one_byte_larger() {
    const LIMIT: i64 = 5 * (1 << 30);
    let source = ObjectInfo { size: LIMIT + 11, ..Default::default() };
    let at_limit = with_hard_quota(Some(&format!("bytes=10-{}", LIMIT + 9))).await;
    let above_limit = with_hard_quota(Some(&format!("bytes=10-{}", LIMIT + 10))).await;
    at_limit.w.state.buckets.bucket_quota_sys.svc_set(None);
    above_limit.w.state.buckets.bucket_quota_sys.svc_set(None);

    let span = at_limit.span(&source).await.unwrap();
    let error = above_limit.span(&source).await.err().expect("a multipart part cannot exceed five GiB");

    assert_eq!((span.offset, span.length), (10, LIMIT));
    assert_eq!(error.code(), &s3s::S3ErrorCode::EntityTooLarge);
}
