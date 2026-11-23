use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use s3lite_bucket_rules::domain::bucket_rules::replication;
use crate::reloc::replication::ReplicateTargetDecision;

/// ReplicateDecision represents replication decision for each target
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReplicateDecision {
    #[serde(rename = "targetsMap")]
    pub targets_map: HashMap<String, ReplicateTargetDecision>,
}

impl ReplicateDecision {
/// ReplicateAny returns true if at least one target qualifies for replication
    pub fn replicate_any(&self) -> bool {
        for target in self.targets_map.values() {
            if target.replicate {
                return true;
            }
        }
        false
    }

/// Synchronous returns true if at least one target qualifies for synchronous replication
    pub fn synchronous(&self) -> bool {
        for target in self.targets_map.values() {
            if target.synchronous {
                return true;
            }
        }
        false
    }

pub fn string(&self) -> String {
        let mut buffer = String::new();
        for (key, value) in self.targets_map.iter() {
            buffer.push_str(&format!("{}={},", key, value.string()));
        }
        match buffer.strip_suffix(',') {
            Some(text) => text.to_string(),
            None => buffer,
        }
    }

/// Set updates ReplicateDecision with target's replication decision
    pub fn set(&mut self, target: ReplicateTargetDecision) {
        // (Go: nil map check; HashMap is always initialised)
        self.targets_map.insert(target.arn.clone(), target);
    }

/// PendingStatus returns a stringified representation of internal replication status with all targets marked as `PENDING`
    pub fn pending_status(&self) -> String {
        let mut buffer = String::new();
        for k in self.targets_map.values() {
            if k.replicate {
                buffer.push_str(&format!("{}={};", k.arn, replication::PENDING.string()));
            }
        }
        buffer
    }
}
