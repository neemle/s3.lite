use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};

/// ResyncTargetDecision is struct that represents resync decision for this target
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ResyncTargetDecision {
    #[serde(rename = "Replicate")]
    pub replicate: bool,
    #[serde(rename = "ResetID")]
    pub reset_id: String,
    #[serde(rename = "ResetBeforeDate")]
    pub reset_before_date: Timestamp,
}
