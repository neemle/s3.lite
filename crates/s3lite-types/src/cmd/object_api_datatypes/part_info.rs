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

// PartInfo - represents individual part metadata.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PartInfo {
    // Part number that identifies the part. This is a positive integer between
    // 1 and 10,000.
    #[serde(rename = "PartNumber")]
    pub part_number: i32,

    // Date and time at which the part was uploaded.
    #[serde(rename = "LastModified")]
    pub last_modified: Timestamp,

    // Entity tag returned when the part was initially uploaded.
    #[serde(rename = "ETag")]
    pub e_tag: String,

    // Size in bytes of the part.
    #[serde(rename = "Size")]
    pub size: i64,

    // Real size of the object uploaded by client.
    #[serde(rename = "ActualSize")]
    pub actual_size: i64,

    // Checksum values
    #[serde(rename = "ChecksumCRC32")]
    pub checksum_crc32: String,
    #[serde(rename = "ChecksumCRC32C")]
    pub checksum_crc32_c: String,
    #[serde(rename = "ChecksumSHA1")]
    pub checksum_sha1: String,
    #[serde(rename = "ChecksumSHA256")]
    pub checksum_sha256: String,
    #[serde(rename = "ChecksumCRC64NVME")]
    pub checksum_crc64_nvme: String,
}
