use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use crate::users::ser_rfc3339_time;

// ---------------------------------------------------------------------------------------------
// IAM items
// ---------------------------------------------------------------------------------------------

/// SRPolicyMapping - represents mapping of a policy to a user or group.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRPolicyMapping {
    #[serde(rename = "userOrGroup")]
    pub user_or_group: String,
    #[serde(rename = "userType")]
    pub user_type: i32,
    #[serde(rename = "isGroup")]
    pub is_group: bool,
    #[serde(rename = "policy")]
    pub policy: String,
    #[serde(rename = "updatedAt", serialize_with = "ser_rfc3339_time")]
    pub updated_at: Timestamp,
}
