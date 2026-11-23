use std::sync::LazyLock;

/// legacyBucketResourceMatch, when true, restores the historical behavior in which a bucket-level request (empty
/// object name) is matched against policy resources as "bucket/", so an object-only pattern such as
/// "arn:aws:s3:::bucket/*" also matches bucket-level actions. It is read once from
/// S3LITE_API_LEGACY_BUCKET_RESOURCE_MATCH=on.
pub(super) static LEGACY_BUCKET_RESOURCE_MATCH: LazyLock<bool> =
    LazyLock::new(|| s3lite_kernel::pkg::envname::var("S3LITE_API_LEGACY_BUCKET_RESOURCE_MATCH").is_some_and(|mode| mode == "on"));
