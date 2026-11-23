//! Recursive removal of a prefix on every drive of a set.
use crate::erasure::ErasureObjects;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::BucketConfigUpdates;
use s3lite_service_core::cmd::hub_ports::{RemoteTargetAdministration, ReplicationStatsUpdates};
use s3lite_types::cmd::DeleteOptions;
use base64::Engine as _;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;

impl ErasureObjects {
    pub async fn delete_all(&self, bucket: &str, prefix: &str) {
        let mut wg = Vec::new();
        for disk in self.get_disks() {
            let Some(disk) = disk else {
                continue;
            };
            wg.push(async move {
                let _ = disk.delete(&GLOBAL_CONTEXT, bucket.to_string(), prefix.to_string(), DeleteOptions {
                    recursive: true,
                    immediate: false,
                    ..Default::default()
                }).await;
            });
        }
        futures::future::join_all(wg).await;
    }
}
