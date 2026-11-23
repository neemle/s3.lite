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
use crate::cmd::object_api_datatypes::part_info::PartInfo;

// ListPartsInfo - represents list of all parts.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ListPartsInfo {
    // Name of the bucket.
    #[serde(rename = "Bucket")]
    pub bucket: String,

    // Name of the object.
    #[serde(rename = "Object")]
    pub object: String,

    // Upload ID identifying the multipart upload whose parts are being listed.
    #[serde(rename = "UploadID")]
    pub upload_id: String,

    // The class of storage used to store the object.
    #[serde(rename = "StorageClass")]
    pub storage_class: String,

    // Part number after which listing begins.
    #[serde(rename = "PartNumberMarker")]
    pub part_number_marker: i32,

    // When a list is truncated, this element specifies the last part in the list,
    // as well as the value to use for the part-number-marker request parameter
    // in a subsequent request.
    #[serde(rename = "NextPartNumberMarker")]
    pub next_part_number_marker: i32,

    // Maximum number of parts that were allowed in the response.
    #[serde(rename = "MaxParts")]
    pub max_parts: i32,

    // Indicates whether the returned list of parts is truncated.
    #[serde(rename = "IsTruncated")]
    pub is_truncated: bool,

    // List of all parts.
    #[serde(rename = "Parts")]
    pub parts: Vec<PartInfo>,

    // Any metadata set during InitMultipartUpload, including encryption headers.
    #[serde(rename = "UserDefined")]
    pub user_defined: HashMap<String, String>,

    // ChecksumAlgorithm if set
    #[serde(rename = "ChecksumAlgorithm")]
    pub checksum_algorithm: String,

    // ChecksumType if set
    #[serde(rename = "ChecksumType")]
    pub checksum_type: String,
}
