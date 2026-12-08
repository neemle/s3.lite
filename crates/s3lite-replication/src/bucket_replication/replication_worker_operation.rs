use crate::*;

/// ReplicationWorkerOperation is a shared interface of replication operations.
// as_any() added to emulate the reference's type switch on the interface value.
pub trait ReplicationWorkerOperation: Send + Sync {
    fn to_mrf_entry(&self) -> MRFReplicateEntry;
    fn as_any(&self) -> &dyn std::any::Any;
}

impl ReplicationWorkerOperation for ReplicateObjectInfo {
    // ToMRFEntry returns the relevant info needed by MRF
    fn to_mrf_entry(&self) -> MRFReplicateEntry {
        MRFReplicateEntry {
            bucket: self.bucket.clone(),
            object: self.name.clone(),
            version_id: self.version_id.clone(),
            sz: self.size,
            retry_count: self.retry_count as i32,
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
#[cfg(test)]
mod tests;
