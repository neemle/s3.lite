use serde::{Deserialize, Serialize};

/// SRSvcAccDelete - delete operation
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRSvcAccDelete {
    #[serde(rename = "accessKey")]
    pub access_key: String,
}
