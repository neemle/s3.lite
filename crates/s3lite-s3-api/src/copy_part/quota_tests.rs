use super::*;
use crate::ctx::Prepared;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, headers, request_with_metadata};
use http::Method;
use s3lite_kernel::domain::kernel::cachevalue;
use s3lite_services::admin_types::{BucketQuota, HARD_QUOTA};
use s3lite_services::cmd::new_bucket_quota_sys_over;
use s3lite_types::cmd::{BucketUsageInfo, DataUsageInfo};
use s3s::dto::CopySource;
use std::collections::HashMap;
use std::time::Duration;

async fn with_hard_quota(range: &str) -> Job {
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
    let (request, _, _) = request_with_metadata(
        "UploadPartCopy",
        ("records", "archive"),
        Method::PUT,
        "/records/archive?uploadId=upload-1&partNumber=1",
        headers(&[
            ("x-amz-copy-source", "/records/source"),
            ("x-amz-copy-source-range", range),
        ]),
        input,
        ScriptedObjects::default(),
        ScriptPolicy::default(),
        ScriptMetadata {
            quota: Some(BucketQuota {
                size: 10,
                type_: HARD_QUOTA,
                ..Default::default()
            }),
            ..Default::default()
        },
    );
    let state = Prepared::of(&request.extensions).state;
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
    Job::prepare(&request).await.unwrap()
}

#[tokio::test]
async fn upload_part_copy_checks_quota_against_the_copied_range() {
    let source = ObjectInfo {
        size: 100,
        ..Default::default()
    };
    let fits = with_hard_quota("bytes=2-6").await;
    let too_large = with_hard_quota("bytes=2-10").await;

    let result = fits.span(&source).await.unwrap();
    assert_eq!((result.offset, result.length), (2, 5));
    let error = too_large
        .span(&source)
        .await
        .err()
        .expect("the part exceeds the remaining quota");
    assert_eq!(error.code().as_str(), "XMinioAdminBucketQuotaExceeded");
}
