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

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename = "objectAttributesChecksum")]
pub struct ObjectAttributesChecksum {
    #[serde(rename = "ChecksumCRC32")]
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub checksum_crc32: String,
    #[serde(rename = "ChecksumCRC32C")]
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub checksum_crc32_c: String,
    #[serde(rename = "ChecksumSHA1")]
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub checksum_sha1: String,
    #[serde(rename = "ChecksumSHA256")]
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub checksum_sha256: String,
    #[serde(rename = "ChecksumCRC64NVME")]
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub checksum_crc64_nvme: String,
    #[serde(rename = "ChecksumType")]
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub checksum_type: String,
}
