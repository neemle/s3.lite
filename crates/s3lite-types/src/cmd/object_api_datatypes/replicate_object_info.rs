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

impl ReplicateObjectInfo {
// ToObjectInfo converts a replication object info to a partial ObjectInfo
    // do not rely on this function to give you correct ObjectInfo, this
    // function is merely and optimization.
    pub fn to_object_info(&self) -> ObjectInfo {
        let ri = self;
        ObjectInfo {
            name: ri.name.clone(),
            bucket: ri.bucket.clone(),
            version_id: ri.version_id.clone(),
            mod_time: ri.mod_time,
            user_tags: ri.user_tags.clone(),
            size: ri.size,
            actual_size: Some(ri.actual_size),
            replication_status: ri.replication_status.clone(),
            replication_status_internal: ri.replication_status_internal.clone(),
            version_purge_status: ri.version_purge_status.clone(),
            version_purge_status_internal: ri.version_purge_status_internal.clone(),
            delete_marker: true,
            user_defined: HashMap::new(),
            checksum: ri.checksum.clone(),
            ..Default::default()
        }
    }
}

// ReplicateObjectInfo represents object info to be replicated
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ReplicateObjectInfo {
    #[serde(rename = "Name")]
    pub name: String,
    #[serde(rename = "Bucket")]
    pub bucket: String,
    #[serde(rename = "VersionID")]
    pub version_id: String,
    #[serde(rename = "ETag")]
    pub e_tag: String,
    #[serde(rename = "Size")]
    pub size: i64,
    #[serde(rename = "ActualSize")]
    pub actual_size: i64,
    #[serde(rename = "ModTime")]
    pub mod_time: Timestamp,
    #[serde(rename = "UserTags")]
    pub user_tags: String,
    #[serde(rename = "SSEC")]
    pub ssec: bool,
    #[serde(rename = "ReplicationStatus")]
    pub replication_status: replication::StatusType,
    #[serde(rename = "ReplicationStatusInternal")]
    pub replication_status_internal: String,
    #[serde(rename = "VersionPurgeStatusInternal")]
    pub version_purge_status_internal: String,
    #[serde(rename = "VersionPurgeStatus")]
    pub version_purge_status: VersionPurgeStatusType,
    #[serde(rename = "ReplicationState")]
    pub replication_state: ReplicationState,
    #[serde(rename = "DeleteMarker")]
    pub delete_marker: bool,

    #[serde(rename = "OpType")]
    pub op_type: replication::Type,
    #[serde(rename = "EventType")]
    pub event_type: String,
    #[serde(rename = "RetryCount")]
    pub retry_count: u32,
    #[serde(rename = "ResetID")]
    pub reset_id: String,
    #[serde(rename = "Dsc")]
    pub dsc: ReplicateDecision,
    #[serde(rename = "ExistingObjResync")]
    pub existing_obj_resync: ResyncDecision,
    #[serde(rename = "TargetArn")]
    pub target_arn: String,
    #[serde(rename = "TargetStatuses")]
    pub target_statuses: HashMap<String, replication::StatusType>,
    #[serde(rename = "TargetPurgeStatuses")]
    pub target_purge_statuses: HashMap<String, VersionPurgeStatusType>,
    #[serde(rename = "ReplicationTimestamp")]
    pub replication_timestamp: Timestamp,
    #[serde(rename = "Checksum")]
    pub checksum: Vec<u8>,
}
