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

// MultipartInfo captures metadata information about the uploadId
// this data structure is used primarily for some internal purposes
// for verifying upload type such as was the upload
// - encrypted
// - compressed
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MultipartInfo {
    // Name of the bucket.
    #[serde(rename = "Bucket")]
    pub bucket: String,

    // Name of the object.
    #[serde(rename = "Object")]
    pub object: String,

    // Upload ID identifying the multipart upload whose parts are being listed.
    #[serde(rename = "UploadID")]
    pub upload_id: String,

    // Date and time at which the multipart upload was initiated.
    #[serde(rename = "Initiated")]
    pub initiated: Timestamp,

    // Any metadata set during InitMultipartUpload, including encryption headers.
    #[serde(rename = "UserDefined")]
    pub user_defined: HashMap<String, String>,
}
