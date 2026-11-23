use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename = "checksumInfoJSON")]
pub(crate) struct ChecksumInfoJSON {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "algorithm")]
    pub algorithm: String,
    #[serde(rename = "hash", default, skip_serializing_if = "String::is_empty")]
    pub hash: String,
}
