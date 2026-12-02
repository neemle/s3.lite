use crate::prelude::*;
use crate::internal::http as xhttp;
use crate::internal::bucket::replication;

#[derive(Debug, Clone, Default)]
pub struct MustReplicateOptions {
    pub meta: HashMap<String, String>,
    pub status: replication::StatusType,
    pub op_type: replication::Type,
    pub replication_request: bool, // incoming request is a replication request
}

impl MustReplicateOptions {
    pub fn replication_status(&self) -> replication::StatusType {
        let status = replication::StatusType::default();
        if let Some(rs) = self.meta.get(xhttp::AMZ_BUCKET_REPLICATION_STATUS) {
            return replication::StatusType(rs.clone());
        }
        status
    }

    pub fn is_existing_object_replication(&self) -> bool {
        self.op_type == replication::EXISTING_OBJECT_REPLICATION_TYPE
    }

    pub fn is_metadata_replication(&self) -> bool {
        self.op_type == replication::METADATA_REPLICATION_TYPE
    }
}
#[cfg(test)]
mod tests;
