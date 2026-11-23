use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "replicateTargetDecision")]
pub struct ReplicateTargetDecision {
    #[serde(rename = "Replicate")]
    pub replicate: bool,     // Replicate to this target
    #[serde(rename = "Synchronous")]
    pub synchronous: bool,   // Synchronous replication configured.
    #[serde(rename = "Arn")]
    pub arn: String,         // ARN of replication target
    #[serde(rename = "ID")]
    pub id: String,
}

impl ReplicateTargetDecision {
pub fn string(&self) -> String {
        format!("{};{};{};{}", self.replicate, self.synchronous, self.arn, self.id)
    }
}
