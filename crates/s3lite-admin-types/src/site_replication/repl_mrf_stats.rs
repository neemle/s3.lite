use serde::{Deserialize, Serialize};

/// ReplMRFStats - replication.ReplMRFStats: current backlog entries in the last 5 minutes
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReplMRFStats {
    #[serde(rename = "failedCount_last5min")]
    pub last_failed_count: u64,
    // Count of unreplicated entries that were dropped after MRF retry limit reached since cluster start.
    #[serde(rename = "droppedCount_since_uptime")]
    pub total_dropped_count: u64,
    // Bytes of unreplicated entries that were dropped after MRF retry limit reached since cluster start.
    #[serde(rename = "droppedBytes_since_uptime")]
    pub total_dropped_bytes: u64,
}
