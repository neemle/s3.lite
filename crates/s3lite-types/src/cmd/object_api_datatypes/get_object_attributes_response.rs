use crate::cmd::object_api_datatypes::zero_i64::is_zero_i64;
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
use crate::cmd::object_api_datatypes::ObjectAttributesChecksum;
use crate::cmd::object_api_datatypes::ObjectAttributesParts;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename = "getObjectAttributesResponse")]
pub struct GetObjectAttributesResponse {
    #[serde(rename = "ETag")]
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub e_tag: String,
    #[serde(rename = "Checksum")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checksum: Option<ObjectAttributesChecksum>,
    #[serde(rename = "ObjectParts")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object_parts: Option<ObjectAttributesParts>,
    #[serde(rename = "StorageClass")]
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub storage_class: String,
    #[serde(rename = "ObjectSize")]
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub object_size: i64,
}
