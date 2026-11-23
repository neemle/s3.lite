use s3lite_time::Timestamp;
use crate::bucket_meta_types::BucketMetadata;

// bucketMetadataUpdate returns the committed snapshot to the caller. meta and
// updatedAt hold the saved state only when changed is true. Local writes always
// change state, because localBucketConfigUpdatedAt is strictly greater than the
// current field time, so their handlers can broadcast meta without rechecking.
#[derive(Default, Clone)]
pub struct BucketMetadataUpdate {
    pub meta: BucketMetadata,
    pub updated_at: Timestamp,
    pub changed: bool,
}
