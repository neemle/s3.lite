use crate::cmd::object_api_datatypes::ReplicateObjectInfo;
use crate::internal::bucket::replication;
use crate::cmd::object_info_impls::target_replication::target_replication_status_of;

impl ReplicateObjectInfo {
/// TargetReplicationStatus - returns replication status of a target
    pub fn target_replication_status(&self, arn: &str) -> replication::StatusType {
        target_replication_status_of(&self.replication_status_internal, arn)
    }
}
