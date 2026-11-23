
// BucketMetadataError - the bucket metadata system cannot answer yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum BucketMetadataError {
    #[error("bucket metadata migration lock unavailable")]
    BucketMetadataMigrationLockUnavailable,
    #[error("bucket metadata not initialized yet")]
    BucketMetadataNotInitialized,
}
