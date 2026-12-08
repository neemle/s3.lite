use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use crate::site_replication::PeerInfo;

/// SRStateInfo - returns the site replication state configured on the local cluster.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRStateInfo {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "peers")]
    pub peers: crate::nullable_map::WireMap<String, PeerInfo>,
    #[serde(rename = "updatedAt")]
    pub updated_at: Timestamp,
    #[serde(rename = "apiVersion", skip_serializing_if = "String::is_empty")]
    pub api_version: String,
}
