use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};

// BucketInfo - represents bucket metadata.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct BucketInfo {
    // Name of the bucket.
    #[serde(rename = "Name")]
    pub name: String,

    // Date and time when the bucket was created.
    #[serde(rename = "Created")]
    pub created: Timestamp,
    #[serde(rename = "Deleted")]
    pub deleted: Timestamp,

    // Bucket features enabled
    #[serde(rename = "Versioning")]
    pub versioning: bool,
    #[serde(rename = "ObjectLocking")]
    pub object_locking: bool,
}
