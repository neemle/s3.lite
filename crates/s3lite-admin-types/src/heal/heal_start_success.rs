use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};

// HealStartSuccess - holds information about a successfully started
// heal operation
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HealStartSuccess {
    #[serde(rename = "clientToken", default)]
    pub client_token: String,
    #[serde(rename = "clientAddress", default)]
    pub client_address: String,
    #[serde(rename = "startTime", default)]
    pub start_time: Timestamp,
}
