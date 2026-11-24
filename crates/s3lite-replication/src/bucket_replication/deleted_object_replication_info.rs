use crate::*;
use crate::internal::bucket::replication;
use crate::bucket_replication::replication_worker_operation::ReplicationWorkerOperation;

/// DeletedObjectReplicationInfo has info on deleted object
#[derive(Debug, Clone, Default)]
pub struct DeletedObjectReplicationInfo {
    pub deleted_object: DeletedObject, // embedded
    pub bucket: String,
    pub event_type: String,
    pub op_type: replication::Type,
    pub reset_id: String,
    pub target_arn: String,
    pub retry_count: i32,
}

impl DeletedObjectReplicationInfo {
    /// isVersionPurge also recognizes the old marker-shaped purge task. Use the
    /// operation's state, rather than one target's possibly missing purge entry.
    pub fn is_version_purge(&self) -> bool {
        !self.deleted_object.version_id.is_empty() || !self.deleted_object.delete_marker_version_id.is_empty() && !self.deleted_object.version_purge_status().empty()
    }

    /// The version the delete is about: the delete marker it creates, else the version it purges.
    pub fn version_id(&self) -> String {
        let removed = &self.deleted_object;
        if removed.delete_marker_version_id.is_empty() { removed.version_id.clone() } else { removed.delete_marker_version_id.clone() }
    }

    /// The object as the notifications about the delete name it.
    pub fn marker_info(&self) -> ObjectInfo {
        ObjectInfo {
            bucket: self.bucket.clone(),
            name: self.deleted_object.object_name.clone(),
            version_id: self.version_id(),
            delete_marker: self.deleted_object.delete_marker,
            ..Default::default()
        }
    }
}

impl DeletedObjectReplicationInfo {
    /// ToMRFEntry returns the relevant info needed by MRF
    pub fn to_mrf_entry(&self) -> MRFReplicateEntry {
        MRFReplicateEntry {
            bucket: self.bucket.clone(),
            object: self.deleted_object.object_name.clone(),
            version_id: self.version_id(),
            retry_count: self.retry_count,
            ..Default::default()
        }
    }
}

impl ReplicationWorkerOperation for DeletedObjectReplicationInfo {
    fn to_mrf_entry(&self) -> MRFReplicateEntry {
        DeletedObjectReplicationInfo::to_mrf_entry(self)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests;
