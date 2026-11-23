use serde::{Deserialize, Serialize};

// only returned by disk

// HealDriveInfo - struct for an individual drive info item.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HealDriveInfo {
    #[serde(rename = "uuid", default)]
    pub uuid: String,
    #[serde(rename = "endpoint", default)]
    pub endpoint: String,
    #[serde(rename = "state", default)]
    pub state: String,
}
