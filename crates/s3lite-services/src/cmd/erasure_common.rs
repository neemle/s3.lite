//! PORT OF go-src/cmd/erasure-common.go (84 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use rand::seq::SliceRandom;

impl ErasureObjects {
    pub(crate) async fn get_online_disks(&self) -> Vec<Arc<dyn StorageAPI>> {
        let mut new_disks: Vec<Arc<dyn StorageAPI>> = Vec::new();
        let disks = (self.get_disks)();
        let mu: parking_lot::Mutex<Vec<Arc<dyn StorageAPI>>> = parking_lot::Mutex::new(Vec::new());
        let mut perm: Vec<usize> = (0..disks.len()).collect();
        perm.shuffle(&mut rand::rng()); // r.Perm(len(disks))
        let mut futs = Vec::new();
        for i in perm {
            let disks = &disks;
            let mu = &mu;
            // go func() { defer wg.Done() ... }()
            futs.push(async move {
                if disks[i].is_none() {
                    return;
                }
                let di = disks[i].as_ref().unwrap().disk_info(&Ctx::background(), DiskInfoOptions::default()).await;
                let di = match di {
                    Err(_) => return,
                    Ok(di) => di,
                };
                if di.healing {
                    // - Do not consume disks which are not reachable
                    //   unformatted or simply not accessible for some reason.
                    //
                    // - Do not consume disks which are being healed
                    //
                    // - Future: skip busy disks
                    return;
                }

                let mut g = mu.lock();
                g.push(disks[i].clone().unwrap());
            });
        }
        futures::future::join_all(futs).await; // wg.Wait()
        new_disks.extend(mu.into_inner());
        new_disks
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
            if disks[i].as_ref().is_some_and(|d| d.is_local()) {
                new_disks.push(disks[i].clone().unwrap());
            }
        }
        new_disks
    }
}
