use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

/// SRBucketInfo - returns all the bucket metadata available for bucket
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRBucketInfo {
    #[serde(rename = "bucket")]
    pub bucket: String,
    #[serde(rename = "policy", with = "admin_rawjson", skip_serializing_if = "Vec::is_empty")]
    pub policy: Vec<u8>, // json.RawMessage
    #[serde(rename = "versioningConfig", skip_serializing_if = "Option::is_none")]
    pub versioning: Option<String>,
    #[serde(rename = "tags", skip_serializing_if = "Option::is_none")]
    pub tags: Option<String>,
    #[serde(rename = "objectLockConfig", skip_serializing_if = "Option::is_none")]
    pub object_lock_config: Option<String>,
    #[serde(rename = "sseConfig", skip_serializing_if = "Option::is_none")]
    pub sse_config: Option<String>,
    #[serde(rename = "replicationConfig", skip_serializing_if = "Option::is_none")]
    pub replication_config: Option<String>,
    #[serde(rename = "quotaConfig", skip_serializing_if = "Option::is_none")]
    pub quota_config: Option<String>,
    #[serde(rename = "expLCConfig", skip_serializing_if = "Option::is_none")]
    pub expiry_lc_config: Option<String>,
    #[serde(rename = "corsConfig", skip_serializing_if = "Option::is_none")]
    pub cors_config: Option<String>,

    #[serde(rename = "policyTimestamp", serialize_with = "ser_go_time")]
    pub policy_updated_at: Timestamp,
    #[serde(rename = "tagTimestamp", serialize_with = "ser_go_time")]
    pub tag_config_updated_at: Timestamp,
    #[serde(rename = "olockTimestamp", serialize_with = "ser_go_time")]
    pub object_lock_config_updated_at: Timestamp,
    #[serde(rename = "sseTimestamp", serialize_with = "ser_go_time")]
    pub sse_config_updated_at: Timestamp,
    #[serde(rename = "versioningTimestamp", serialize_with = "ser_go_time")]
    pub versioning_config_updated_at: Timestamp,
    #[serde(rename = "replicationConfigTimestamp", serialize_with = "ser_go_time")]
    pub replication_config_updated_at: Timestamp,
    #[serde(rename = "quotaTimestamp", serialize_with = "ser_go_time")]
    pub quota_config_updated_at: Timestamp,
    #[serde(rename = "expLCTimestamp", serialize_with = "ser_go_time")]
    pub expiry_lc_config_updated_at: Timestamp,
    #[serde(rename = "corsTimestamp", serialize_with = "ser_go_time")]
    pub cors_config_updated_at: Timestamp,

    #[serde(rename = "bucketTimestamp", serialize_with = "ser_go_time")]
    pub created_at: Timestamp,
    #[serde(rename = "bucketDeletedTimestamp", serialize_with = "ser_go_time")]
    pub deleted_at: Timestamp,

    #[serde(rename = "location", skip_serializing_if = "String::is_empty")]
    pub location: String,
}
