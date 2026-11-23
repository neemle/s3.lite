use s3lite_time::Timestamp;

/// BucketInfo container for bucket metadata.
#[derive(Debug, Clone, Default)]
pub struct BucketInfo {
    // The name of the bucket.
    pub name: String,
    // Date the bucket was created.
    pub creation_date: Timestamp,
}
