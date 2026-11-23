use crate::prelude::*;
use crate::*;
use s3lite_time::Timestamp;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename = "rebalanceInfo")]
pub struct RebalanceInfo {
    #[serde(rename = "startTs")]
    pub start_time: Timestamp, // Time at which rebalance-start was issued
    #[serde(rename = "stopTs")]
    pub end_time: Timestamp, // Time at which rebalance operation completed or rebalance-stop was called
    #[serde(rename = "status")]
    pub status: RebalStatus, // Current state of rebalance operation. One of Started|Stopped|Completed|Failed.
}
