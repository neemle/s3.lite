use std::sync::LazyLock;

/// legacyBucketResourceMatch, when true, restores the historical behavior in which a bucket-level request (empty
/// object name) is matched against policy resources as "bucket/", so an object-only pattern such as
/// "arn:aws:s3:::bucket/*" also matches bucket-level actions. It is read once from
/// S3LITE_API_LEGACY_BUCKET_RESOURCE_MATCH=on.
pub(super) static LEGACY_BUCKET_RESOURCE_MATCH: LazyLock<bool> =
    LazyLock::new(|| legacy_match_of(s3lite_kernel::pkg::envname::var("S3LITE_API_LEGACY_BUCKET_RESOURCE_MATCH")));

/// Whether the setting asks for the legacy match: only `on` does.
pub(super) fn legacy_match_of(mode: Option<String>) -> bool {
    mode.is_some_and(|mode| mode == "on")
}
