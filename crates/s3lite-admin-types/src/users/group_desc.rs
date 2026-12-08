use crate::ser_rfc3339_time;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};

/// GroupDesc is a type that holds group info along with the policy attached to it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GroupDesc {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "status")]
    pub status: String,
    #[serde(rename = "members")]
    pub members: Vec<String>,
    #[serde(rename = "policy")]
    pub policy: String,
    #[serde(rename = "updatedAt", serialize_with = "ser_rfc3339_time")]
    pub updated_at: Timestamp,
}
