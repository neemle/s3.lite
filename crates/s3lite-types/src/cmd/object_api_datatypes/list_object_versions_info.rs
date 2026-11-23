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
use crate::cmd::object_api_datatypes::object_info::ObjectInfo;

// ListObjectVersionsInfo - container for list objects versions.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ListObjectVersionsInfo {
    // Indicates whether the returned list objects response is truncated. A
    // value of true indicates that the list was truncated. The list can be truncated
    // if the number of objects exceeds the limit allowed or specified
    // by max keys.
    #[serde(rename = "IsTruncated")]
    pub is_truncated: bool,

    // When response is truncated (the IsTruncated element value in the response is true),
    // you can use the key name in this field as marker in the subsequent
    // request to get next set of objects.
    //
    // NOTE: AWS S3 returns NextMarker only if you have delimiter request parameter specified,
    //       s3.lite always returns NextMarker.
    #[serde(rename = "NextMarker")]
    pub next_marker: String,

    // NextVersionIDMarker may be set of IsTruncated is true
    #[serde(rename = "NextVersionIDMarker")]
    pub next_version_id_marker: String,

    // List of objects info for this request.
    #[serde(rename = "Objects")]
    pub objects: Vec<ObjectInfo>,

    // List of prefixes for this request.
    #[serde(rename = "Prefixes")]
    pub prefixes: Vec<String>,
}
