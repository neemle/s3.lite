//! PORT OF go-src/cmd/erasure-common.go (84 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use rand::seq::SliceRandom;

impl ErasureObjects {
    pub(crate) async fn get_online_disks(&self) -> Vec<Arc<dyn StorageAPI>> {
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

    pub(crate) async fn get_online_local_disks(&self) -> Vec<Arc<dyn StorageAPI>> {
        let mut new_disks: Vec<Arc<dyn StorageAPI>> = Vec::new();
        let disks = self.get_online_disks().await;

        // Based on the random shuffling return back randomized disks.
        let mut perm: Vec<usize> = (0..disks.len()).collect();
        perm.shuffle(&mut rand::rng());

        for i in perm {
            if disks[i].is_local() {
                new_disks.push(disks[i].clone());
            }
        }

        new_disks
    }

    pub(crate) fn get_local_disks(&self) -> Vec<Arc<dyn StorageAPI>> {
        let mut new_disks: Vec<Arc<dyn StorageAPI>> = Vec::new();
        let disks = (self.get_disks)();
        // Based on the random shuffling return back randomized disks.
        let mut perm: Vec<usize> = (0..disks.len()).collect();
        perm.shuffle(&mut rand::rng());
        for i in perm {
            if disks[i].as_ref().is_some_and(|disk| disk.is_local()) {
                new_disks.push(disks[i].clone().unwrap());
            }
        }
        new_disks
    }
}
