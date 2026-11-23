use crate::prelude::*;
use crate::admin_types;
use s3lite_time::Timestamp;

/// srStateV1 represents version 1 of the site replication state persistence
/// format.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename = "srStateV1")]
pub struct SrStateV1 {
    #[serde(rename = "name")]
    pub name: String,

    // Peers maps peers by their deploymentID
    #[serde(rename = "peers", default)]
    pub peers: HashMap<String, admin_types::PeerInfo>,
    #[serde(rename = "serviceAccountAccessKey", default)]
    pub service_account_access_key: String,
    #[serde(rename = "updatedAt", default)]
    pub updated_at: Timestamp,
}
