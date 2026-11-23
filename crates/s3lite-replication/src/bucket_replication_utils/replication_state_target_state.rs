use crate::*;
use s3lite_types::reloc::replication::ReplicationState;

/// `targetState` builds a `replicatedTargetInfo` (it stays in the root with the replication workers), so it cannot be an
/// inherent method of `ReplicationState`, which lives in `s3lite-types`; the extension trait keeps the call syntax.
pub trait ReplicationStateTargetState {
    /// TargetState returns replicatedInfos struct initialized with the previous state of replication
    fn target_state(&self, arn: &str) -> ReplicatedTargetInfo;
}

impl ReplicationStateTargetState for ReplicationState {
    fn target_state(&self, arn: &str) -> ReplicatedTargetInfo {
        ReplicatedTargetInfo {
            arn: arn.to_string(),
            prev_replication_status: self.targets.get(arn).cloned().unwrap_or_default(),
            version_purge_status: self.purge_targets.get(arn).cloned().unwrap_or_default(),
            resync_timestamp: self.reset_statuses_map.get(arn).cloned().unwrap_or_default(),
            ..Default::default()
        }
    }
}
