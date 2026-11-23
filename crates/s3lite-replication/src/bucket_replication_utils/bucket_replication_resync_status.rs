use crate::*;
use crate::prelude::*;
use s3lite_time::Timestamp;

/// BucketReplicationResyncStatus captures current replication resync status
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BucketReplicationResyncStatus {
    #[serde(rename = "version", alias = "v")]
    pub version: i32,
    /// map of remote arn to their resync status for a bucket
    #[serde(rename = "resyncMap", alias = "brs", default, skip_serializing_if = "HashMap::is_empty")]
    pub targets_map: HashMap<String, TargetReplicationResyncStatus>,
    #[serde(rename = "id", alias = "id")]
    pub id: i32,
    #[serde(rename = "lastUpdate", alias = "lu")]
    pub last_update: Timestamp,
}

impl BucketReplicationResyncStatus {
    pub fn clone_tgt_stats(&self) -> HashMap<String, TargetReplicationResyncStatus> {
        let mut statuses: HashMap<String, TargetReplicationResyncStatus> = HashMap::new();
        statuses.extend(self.targets_map.iter().map(|(k, status)| (k.clone(), status.clone())));
        statuses
    }
}
