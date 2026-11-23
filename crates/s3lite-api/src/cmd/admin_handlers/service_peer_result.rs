use crate::prelude::*;
use crate::admin_types;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "servicePeerResult")]
pub struct ServicePeerResult {
    #[serde(rename = "host")]
    pub host: String,
    #[serde(rename = "err", default, skip_serializing_if = "String::is_empty")]
    pub err: String,
    #[serde(rename = "waitingDrives", default, skip_serializing_if = "HashMap::is_empty")]
    pub waiting_drives: HashMap<String, admin_types::DiskMetrics>,
}
