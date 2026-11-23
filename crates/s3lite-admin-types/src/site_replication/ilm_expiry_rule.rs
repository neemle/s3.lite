use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use crate::users::ser_go_time;

/// ILMExpiryRule - represents an ILM expiry rule
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ILMExpiryRule {
    #[serde(rename = "ilm-rule")]
    pub ilm_rule: String,
    #[serde(rename = "bucket")]
    pub bucket: String,
    #[serde(rename = "updatedAt", serialize_with = "ser_go_time")]
    pub updated_at: Timestamp,
}
