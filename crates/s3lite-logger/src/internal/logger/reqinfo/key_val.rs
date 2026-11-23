use serde::{Deserialize, Serialize};

// KeyVal - appended to ReqInfo.Tags
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct KeyVal {
    #[serde(rename = "Key")]
    pub key: String,
    #[serde(rename = "Val")]
    pub val: String,
}
