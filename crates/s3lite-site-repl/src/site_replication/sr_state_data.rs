use crate::SrStateV1;
use s3lite_kernel::domain::kernel::wire_json;
use serde::{Deserialize, Serialize};

/// srStateData represents the format of the current `srStateFile`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename = "srStateData")]
pub struct SrStateData {
    #[serde(rename = "version")]
    pub version: i32,

    #[serde(rename = "srState")]
    pub sr_state: SrStateV1,
}

impl SrStateData {
    /// The bytes of the state file, as the other servers that read it write them.
    pub fn to_stored(&self) -> serde_json::Result<Vec<u8>> {
        wire_json::to_vec(self)
    }
}
