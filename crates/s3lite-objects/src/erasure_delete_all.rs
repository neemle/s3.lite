//! Recursive removal of a prefix on every drive of a set.
use crate::erasure::ErasureObjects;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::BucketConfigUpdates;
use s3lite_service_core::cmd::hub_ports::{RemoteTargetAdministration, ReplicationStatsUpdates};
use s3lite_types::cmd::DeleteOptions;
use s3lite_xl_storage::cmd::disk;
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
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
