use super::*;

struct FixedBucketVersioning {
    enabled: bool,
    suspended: bool,
}

s3lite_service_core::impl_hub_any!(FixedBucketVersioning);

#[async_trait::async_trait]
impl crate::BucketVersioningQueries for FixedBucketVersioning {
    async fn enabled(&self, _bucket: &str) -> bool {
        panic!("restore uses the prefix-level versioning query")
    }

    async fn prefix_enabled(&self, bucket: &str, prefix: &str) -> bool {
        assert_eq!((bucket, prefix), ("archive", "folder/report.csv"));
        self.enabled
    }

    async fn suspended(&self, _bucket: &str) -> bool {
        panic!("restore uses the prefix-level suspension query")
    }

    async fn prefix_suspended(&self, bucket: &str, prefix: &str) -> bool {
        assert_eq!((bucket, prefix), ("archive", "folder/report.csv"));
        self.suspended
    }

    async fn get_value(&self, _bucket: &str) -> anyhow::Result<s3lite_bucket_rules::internal::bucket::versioning::Versioning> {
        panic!("restore only needs the prefix flags")
    }
}

#[tokio::test]
async fn restore_options_request_the_prefix_flags_and_preserve_the_explicit_or_null_revision() {
    use crate::{ReqHead, post_restore_opts};
    use s3lite_types::cmd::InvalidArgument;

    let ctx = Ctx::background();
    let bucket = "archive";
    let object = "folder/report.csv";
    let selected = "00000000-0000-0000-0000-000000000004";
    let explicit = format!("/archive/folder/report.csv?restore&versionId=%20{selected}%20");
    let head = |target: &str| {
        ReqHead::new(&http::Method::POST, &target.parse::<http::Uri>().unwrap(), &http::HeaderMap::new(), "", false)
    };
    let request = head(&explicit);
    for (enabled, suspended) in [(true, false), (false, true)] {
        let app = AppState::new();
        app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(FixedBucketVersioning { enabled, suspended })));
        let options = post_restore_opts(&app.buckets, &ctx, &request, bucket, object).await.unwrap();
        assert_eq!((options.versioned, options.version_suspended), (enabled, suspended));
        assert_eq!(options.version_id, selected);
    }

    let app = AppState::new();
    app.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(FixedBucketVersioning { enabled: false, suspended: false })));
    let error = post_restore_opts(&app.buckets, &ctx, &request, bucket, object).await.err().unwrap();
    let error = error.downcast_ref::<InvalidArgument>().unwrap();
    assert_eq!((error.bucket.as_str(), error.object.as_str()), (bucket, object));

    let null = head("/archive/folder/report.csv?restore&versionId=null");
    let options = post_restore_opts(&app.buckets, &ctx, &null, bucket, object).await.unwrap();
    assert_eq!(options.version_id, "null");
    assert!(!options.versioned && !options.version_suspended);
    let latest = head("/archive/folder/report.csv?restore");
    assert!(post_restore_opts(&app.buckets, &ctx, &latest, bucket, object).await.unwrap().version_id.is_empty());
}
