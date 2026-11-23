//! PORT OF go-src/cmd/erasure-common.go (84 lines)
#![warn(unused_must_use)]
use crate::erasure::ErasureObjects;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::DiskInfoOptions;
use base64::Engine as _;
use std::sync::Arc;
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
