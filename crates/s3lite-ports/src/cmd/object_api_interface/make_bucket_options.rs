use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};

// MakeBucketOptions represents bucket options for ObjectLayer bucket operations
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct MakeBucketOptions {
    #[serde(rename = "LockEnabled")]
    pub lock_enabled: bool,
    #[serde(rename = "VersioningEnabled")]
    pub versioning_enabled: bool,
    #[serde(rename = "ForceCreate")]
    pub force_create: bool,          // Create buckets even if they are already created.
    #[serde(rename = "CreatedAt")]
    pub created_at: Timestamp,   // only for site replication
    #[serde(rename = "NoLock")]
    pub no_lock: bool,               // does not lock the make bucket call if set to 'true'
}
