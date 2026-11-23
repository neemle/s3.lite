use serde::{Deserialize, Serialize};
use crate::cmd::bucket_stats::ReplQNodeStats;

/// ReplicationQueueStats holds overall queue stats for replication
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ReplicationQueueStats {
    #[serde(rename = "nodes")]
    pub nodes: Vec<ReplQNodeStats>,
    #[serde(rename = "uptime")]
    pub uptime: i64,
}
