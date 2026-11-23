//! PORT OF go-src/cmd/erasure-common.go (84 lines)
#![warn(unused_must_use)]
use crate::erasure::ErasureObjects;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::DiskInfoOptions;
use s3lite_xl_storage::cmd::disk;
use std::sync::Arc;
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
use s3lite_ctx::Ctx;
use rand::seq::SliceRandom;

impl ErasureObjects {
    pub async fn get_online_disks(&self) -> Vec<Arc<dyn StorageAPI>> {
        let disks = (self.get_disks)();
        let mut shuffled: Vec<usize> = (0..disks.len()).collect();
        shuffled.shuffle(&mut rand::rng());
        let probes = shuffled.into_iter().map(|index| Self::online_disk(disks[index].clone()));
        futures::future::join_all(probes).await.into_iter().flatten().collect()
    }

    /// Returns the disk when it is reachable and not being healed.
    ///
    /// Disks that are unformatted, not accessible or being healed are not consumed.
    async fn online_disk(disk: Option<Arc<dyn StorageAPI>>) -> Option<Arc<dyn StorageAPI>> {
        let disk = disk?;
        let info = disk.disk_info(&Ctx::background(), DiskInfoOptions::default()).await.ok()?;
        (!info.healing).then_some(disk)
    }

    pub async fn get_online_local_disks(&self) -> Vec<Arc<dyn StorageAPI>> {
        let mut local: Vec<Arc<dyn StorageAPI>> = self.get_online_disks().await.into_iter().filter(|disk| disk.is_local()).collect();
        // Based on the random shuffling return back randomized disks.
        local.shuffle(&mut rand::rng());
        local
    }

    pub fn get_local_disks(&self) -> Vec<Arc<dyn StorageAPI>> {
        let mut local: Vec<Arc<dyn StorageAPI>> = (self.get_disks)().into_iter().flatten().filter(|disk| disk.is_local()).collect();
        // Based on the random shuffling return back randomized disks.
        local.shuffle(&mut rand::rng());
        local
    }
}
