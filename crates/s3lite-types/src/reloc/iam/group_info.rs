use crate::reloc::iam::path_policy::wire_null_vec;
use crate::reloc::iam::wire_time_map;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// GroupInfo contains info about a group
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct GroupInfo {
    #[serde(rename = "revokedBefore", default, with = "s3lite_time::rfc3339_field")]
    pub revoked_before: Timestamp,
    #[serde(rename = "memberGrants", default, skip_serializing_if = "HashMap::is_empty", with = "wire_time_map")]
    pub member_grants: HashMap<String, Timestamp>,
    #[serde(rename = "deleted", default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    #[serde(rename = "version", default)]
    pub version: i64,
    #[serde(rename = "status", default)]
    pub status: String,
    #[serde(rename = "members", default, deserialize_with = "wire_null_vec")]
    pub members: Vec<String>,
    #[serde(rename = "updatedAt", default, with = "s3lite_time::rfc3339_field")]
    pub updated_at: Timestamp,
}
