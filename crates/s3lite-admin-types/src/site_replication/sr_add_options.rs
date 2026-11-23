use serde::{Deserialize, Serialize};

/// SRAddOptions holds SR Add options
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRAddOptions {
    #[serde(rename = "ReplicateILMExpiry")]
    pub replicate_ilm_expiry: bool,
}
