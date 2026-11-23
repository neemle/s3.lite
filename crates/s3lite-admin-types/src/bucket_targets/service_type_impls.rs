use crate::ServiceType;
use crate::bucket_targets::REPLICATION_SERVICE;

impl ServiceType {
/// IsValid returns true if ARN type represents replication
    pub fn is_valid(&self) -> bool {
        *self == REPLICATION_SERVICE
    }
}
