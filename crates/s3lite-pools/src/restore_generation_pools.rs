use s3lite_ports::ports::locking::RWLocker;
use crate::erasure_server_pool::ErasureServerPools;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_erasure::prelude::Engine as _;
use s3lite_etcd::cmd::Engine as _;
use s3lite_metacache::prelude::Engine as _;
use s3lite_ports::prelude::Engine as _;
use s3lite_service_core::prelude::Engine as _;
use s3lite_types::prelude::Engine as _;
use s3lite_xl_storage::prelude::Engine as _;
use std::sync::Arc;

impl ErasureServerPools {
    // restoreLock is the object lock that restores and their status updates
    // share: the lock every write of the object takes.
    pub fn restore_lock(&self, bucket: &str, object: &str) -> Arc<dyn RWLocker> {
        self.new_object_ns_lock(bucket, object)
    }
}
