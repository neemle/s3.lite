use serde::{Deserialize, Serialize};

/// CommonPrefix container for prefix response.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CommonPrefix {
    #[serde(rename = "Prefix", default)]
    pub prefix: String,
}
