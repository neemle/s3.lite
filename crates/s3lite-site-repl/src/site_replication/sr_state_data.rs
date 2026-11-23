use crate::SrStateV1;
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
