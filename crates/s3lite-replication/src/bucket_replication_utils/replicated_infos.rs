use crate::*;
use s3lite_time::Timestamp;
use crate::internal::bucket::replication;
use s3lite_types::reloc::replication::VersionPurgeStatusType;

//go:generate msgp -file=$GOFILE

#[derive(Debug, Clone, Default)]
pub struct ReplicatedInfos {
    pub replication_time_stamp: Timestamp,
    pub targets: Vec<ReplicatedTargetInfo>,
}

impl ReplicatedInfos {
    /// ReplicationAttempted returns true if replication was attempted on any of the targets for the object version
    /// queued
    pub fn replication_resynced(&self) -> bool {
        for target in self.targets.iter() {
            if target.empty() || !target.replication_resynced {
                continue;
            }
            return true;
        }
        false
    }

    pub fn replication_status_internal(&self) -> String {
        let mut status = String::new();
        for target in self.targets.iter() {
            if target.empty() {
                continue;
            }
            status.push_str(&format!("{}={};", target.arn, target.replication_status.string()));
        }
        status
    }

    pub fn replication_status(&self) -> replication::StatusType {
        if self.targets.is_empty() {
            return replication::StatusType("".to_string());
        }
        let mut completed = 0;
        for target in self.targets.iter() {
            if target.replication_status == *replication::FAILED {
                return replication::FAILED.clone();
            } else if target.replication_status == *replication::COMPLETED {
                completed += 1;
            }
        }
        if completed == self.targets.len() {
            return replication::COMPLETED.clone();
        }
        replication::PENDING.clone()
    }

    pub fn version_purge_status(&self) -> VersionPurgeStatusType {
        if self.targets.is_empty() {
            return replication::VersionPurgeStatusType("".to_string());
        }
        let mut completed = 0;
        for target in self.targets.iter() {
            if target.version_purge_status == *replication::VERSION_PURGE_FAILED {
                return replication::VERSION_PURGE_FAILED.clone();
            } else if target.version_purge_status == *replication::VERSION_PURGE_COMPLETE {
                completed += 1;
            }
        }
        if completed == self.targets.len() {
            return replication::VERSION_PURGE_COMPLETE.clone();
        }
        replication::VERSION_PURGE_PENDING.clone()
    }

    pub fn version_purge_status_internal(&self) -> String {
        let mut status = String::new();
        for target in self.targets.iter() {
            if target.empty() {
                continue;
            }
            if target.version_purge_status.empty() {
                continue;
            }
            status.push_str(&format!("{}={};", target.arn, target.version_purge_status));
        }
        status
    }

    pub fn action(&self) -> ReplicationAction {
        for target in self.targets.iter() {
            if target.empty() {
                continue;
            }
            // rely on replication action from target that actually performed replication now.
            if target.prev_replication_status != *replication::COMPLETED {
                return target.replication_action.clone();
            }
        }
        REPLICATE_NONE.clone()
    }
}
