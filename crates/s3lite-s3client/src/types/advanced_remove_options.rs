use s3lite_time::Timestamp;
use crate::types::ReplicationStatus;

#[derive(Debug, Clone, Default)]
pub struct AdvancedRemoveOptions {
    pub replication_delete_marker: bool,
    pub replication_status: ReplicationStatus,
    pub replication_m_time: Timestamp,
    pub replication_request: bool,
    pub replication_validity_check: bool,
}
