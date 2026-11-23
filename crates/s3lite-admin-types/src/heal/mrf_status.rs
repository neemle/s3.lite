use serde::{Deserialize, Serialize};

// MRFStatus exposes MRF metrics of a server
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MRFStatus {
    #[serde(rename = "bytes_healed", default)]
    pub bytes_healed: u64,
    #[serde(rename = "items_healed", default)]
    pub items_healed: u64,
}
