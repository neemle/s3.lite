use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use crate::users::{admin_rawjson, ser_rfc3339_time};

/// SRIAMPolicy - represents an IAM policy.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRIAMPolicy {
    #[serde(rename = "policy", with = "admin_rawjson")]
    pub policy: Vec<u8>, // json.RawMessage
    #[serde(rename = "updatedAt", serialize_with = "ser_rfc3339_time")]
    pub updated_at: Timestamp,
}
