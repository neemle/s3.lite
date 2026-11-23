use s3lite_ports::ports::locking::RWLocker;
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::internal::http as xhttp;

impl ErasureServerPools {
    // restoreLock is the object lock that restores and their status updates
    // share: the lock every write of the object takes.
    pub fn restore_lock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        self.new_object_ns_lock(bucket, object)
    }
}
