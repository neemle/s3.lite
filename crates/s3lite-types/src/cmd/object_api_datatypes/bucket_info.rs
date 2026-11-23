use s3lite_time::Timestamp;
use crate::cmd::xl_storage_format_v1::ObjectPartInfo;
use crate::reloc::readers::PutObjReader;
use crate::reloc::replication::{ReplicateDecision, ReplicationState, ResyncDecision, VersionPurgeStatusType};
use crate::reloc::usage_cache::{
    DATA_USAGE_BUCKET_LEN, DATA_USAGE_BUCKET_LEN_V1, DATA_USAGE_VERSION_LEN,
    OBJECTS_HISTOGRAM_INTERVALS, OBJECTS_HISTOGRAM_INTERVALS_V1, OBJECTS_VERSION_COUNT_INTERVALS,
    ObjectHistogramInterval, TierStats, msgp,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use chrono::Utc;
use crate::internal::bucket::replication;
use crate::internal::hash;
use crate::admin_types;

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
