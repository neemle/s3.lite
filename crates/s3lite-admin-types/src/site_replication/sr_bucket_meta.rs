use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

// ---------------------------------------------------------------------------------------------
// Bucket metadata
// ---------------------------------------------------------------------------------------------

/// SRBucketMeta - represents a bucket metadata change that will be copied to a peer.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRBucketMeta {
    #[serde(rename = "type")]
    pub type_: String,
    #[serde(rename = "bucket")]
    pub bucket: String,
    #[serde(rename = "policy", with = "admin_rawjson", skip_serializing_if = "Vec::is_empty")]
    pub policy: Vec<u8>, // json.RawMessage

    // Since versioning config does not have a json representation, we use
    // xml byte presentation directly.
    #[serde(rename = "versioningConfig", skip_serializing_if = "Option::is_none")]
    pub versioning: Option<String>,

    // Since tags does not have a json representation, we use its xml byte
    // representation directly.
    #[serde(rename = "tags", skip_serializing_if = "Option::is_none")]
    pub tags: Option<String>,

    // Since object lock does not have a json representation, we use its xml
    // byte representation.
    #[serde(rename = "objectLockConfig", skip_serializing_if = "Option::is_none")]
    pub object_lock_config: Option<String>,

    // Since SSE config does not have a json representation, we use its xml
    // byte respresentation.
    #[serde(rename = "sseConfig", skip_serializing_if = "Option::is_none")]
    pub sse_config: Option<String>,

    // Quota config is represented in json
    #[serde(rename = "quota", with = "admin_rawjson", skip_serializing_if = "Vec::is_empty")]
    pub quota: Vec<u8>, // json.RawMessage

    // Since lifecycle expiry config does not have a json representation, we use its xml
    // byte respresentation.
    #[serde(rename = "expLCConfig", skip_serializing_if = "Option::is_none")]
    pub expiry_lc_config: Option<String>,

    // Since CORS config does not have a json representation, we use its xml
    // byte representation.
    #[serde(rename = "cors", skip_serializing_if = "Option::is_none")]
    pub cors: Option<String>,

    // Replication config (xml) - only used when reporting bucket info.
    #[serde(rename = "replicationConfig", skip_serializing_if = "Option::is_none")]
    pub replication_config: Option<String>,

    #[serde(rename = "location", skip_serializing_if = "String::is_empty")]
    pub location: String,

    #[serde(rename = "createdAt", serialize_with = "ser_go_time")]
    pub created_at: Timestamp,

    // Time at which the entity was updated
    #[serde(rename = "updatedAt", serialize_with = "ser_go_time")]
    pub updated_at: Timestamp,
}
