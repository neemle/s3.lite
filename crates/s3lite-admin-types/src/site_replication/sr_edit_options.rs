use serde::{Deserialize, Serialize};

/// SREditOptions holds SR Edit options
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SREditOptions {
    #[serde(rename = "DisableILMExpiryReplication")]
    pub disable_ilm_expiry_replication: bool,
    #[serde(rename = "EnableILMExpiryReplication")]
    pub enable_ilm_expiry_replication: bool,
}
