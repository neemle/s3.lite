use crate::reloc::replication::timed::*;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use std::sync::atomic::{AtomicU64, Ordering};
use parking_lot::Mutex;
use regex::Regex;
use s3lite_kernel::domain::kernel::units;
use s3lite_bucket_rules::domain::bucket_rules::replication;
use crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use crate::reloc::replication::target_replication::{get_composite_replication_status, get_composite_version_purge_status};
use crate::reloc::replication::version_purge_status_type::VersionPurgeStatusType;

/// ReplicationState represents internal replication state
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReplicationState {
    #[serde(rename = "ReplicaTimeStamp")]
    pub replica_time_stamp: Timestamp,         // timestamp when last replica update was received
    #[serde(rename = "ReplicaStatus")]
    pub replica_status: replication::StatusType,  // replica statusstringis
    #[serde(rename = "DeleteMarker")]
    pub delete_marker: bool,                      // represents DeleteMarker replication state
    #[serde(rename = "ReplicationTimeStamp")]
    pub replication_time_stamp: Timestamp,     // timestamp when last replication activity happened
    #[serde(rename = "ReplicationStatusInternal")]
    pub replication_status_internal: String,       // stringified representation of all replication activity
    // VersionPurgeStatusInternal is internally in the format "arn1=PENDING;arn2=COMPLETED;"
    #[serde(rename = "VersionPurgeStatusInternal")]
    pub version_purge_status_internal: String,                      // stringified representation of all version purge statuses
    #[serde(rename = "ReplicateDecisionStr")]
    pub replicate_decision_str: String,                            // stringified representation of replication decision for each target
    #[serde(rename = "Targets")]
    pub targets: HashMap<String, replication::StatusType>,       // map of ARN->replication status for ongoing replication activity
    #[serde(rename = "PurgeTargets")]
    pub purge_targets: HashMap<String, VersionPurgeStatusType>,   // map of ARN->VersionPurgeStatus for all the targets
    #[serde(rename = "ResetStatusesMap")]
    pub reset_statuses_map: HashMap<String, String>,               // map of ARN-> stringified reset id and timestamp for all the targets
}

impl ReplicationState {
/// CompositeReplicationStatus returns overall replication status for the object version being replicated.
    pub fn composite_replication_status(&self) -> replication::StatusType {
        if self.replication_status_internal != "" {
            let current = replication::StatusType(self.replication_status_internal.clone());
            let known = [&*replication::PENDING, &*replication::COMPLETED, &*replication::FAILED, &*replication::REPLICA];
            if known.iter().any(|k| current == **k) {
                // for backward compatibility
                return current;
            }
            return self.composite_from_targets();
        }
        if !self.replica_status.empty() {
            return self.replica_status.clone();
        }
        replication::StatusType::default()
    }

/// The overall status derived from the per-target statuses.
    fn composite_from_targets(&self) -> replication::StatusType {
        let repl_status = get_composite_replication_status(&self.targets);
        // return REPLICA status if replica received timestamp is later than replication timestamp
        // provided object replication completed for all targets.
        if self.replica_time_stamp == Timestamp::epoch() || self.replica_time_stamp.is_zero() {
            return repl_status;
        }
        if repl_status == *replication::COMPLETED && self.replica_time_stamp > self.replication_time_stamp {
            return self.replica_status.clone();
        }
        repl_status
    }

/// CompositeVersionPurgeStatus returns overall replication purge status for the permanent delete being replicated.
    pub fn composite_version_purge_status(&self) -> VersionPurgeStatusType {
        let current = replication::VersionPurgeStatusType(self.version_purge_status_internal.clone());
        if current == *replication::VERSION_PURGE_PENDING || current == *replication::VERSION_PURGE_COMPLETE || current == *replication::VERSION_PURGE_FAILED {
            // for backward compatibility
            replication::VersionPurgeStatusType(self.version_purge_status_internal.clone())
        } else {
            get_composite_version_purge_status(&self.purge_targets)
        }
    }
}
