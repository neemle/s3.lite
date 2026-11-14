//! PORT OF go-src/cmd/erasure-common.go (84 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::context;
use rand::seq::SliceRandom;

impl erasureObjects {
    pub async fn getOnlineDisks(&self) -> Vec<Arc<dyn StorageAPI>> {
        let mut newDisks: Vec<Arc<dyn StorageAPI>> = Vec::new();
        let disks = (self.getDisks)();
        let mu: parking_lot::Mutex<Vec<Arc<dyn StorageAPI>>> = parking_lot::Mutex::new(Vec::new());
        let mut perm: Vec<usize> = (0..disks.len()).collect();
        perm.shuffle(&mut rand::thread_rng()); // r.Perm(len(disks))
        let mut futs = Vec::new();
        for i in perm {
            let disks = &disks;
            let mu = &mu;
            // go func() { defer wg.Done() ... }()
            futs.push(async move {
                if disks[i].is_none() {
                    return;
                }
                let di = disks[i].as_ref().unwrap().DiskInfo(&context::Background(), DiskInfoOptions::default()).await;
                let di = match di {
                    Err(_) => return,
                    Ok(di) => di,
                };
                if di.Healing {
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
        newDisks.extend(mu.into_inner());
        newDisks
    }

    pub async fn getOnlineLocalDisks(&self) -> Vec<Arc<dyn StorageAPI>> {
        let mut newDisks: Vec<Arc<dyn StorageAPI>> = Vec::new();
        let disks = self.getOnlineDisks().await;

        // Based on the random shuffling return back randomized disks.
        let mut perm: Vec<usize> = (0..disks.len()).collect();
        perm.shuffle(&mut rand::thread_rng());

        for i in perm {
            if disks[i].IsLocal() {
                newDisks.push(disks[i].clone());
            }
        }

        newDisks
    }

    pub fn getLocalDisks(&self) -> Vec<Arc<dyn StorageAPI>> {
        let mut newDisks: Vec<Arc<dyn StorageAPI>> = Vec::new();
        let disks = (self.getDisks)();
        // Based on the random shuffling return back randomized disks.
        let mut perm: Vec<usize> = (0..disks.len()).collect();
        perm.shuffle(&mut rand::thread_rng());
        for i in perm {
            if disks[i].is_some() && disks[i].as_ref().unwrap().IsLocal() {
                newDisks.push(disks[i].clone().unwrap());
            }
        }
        newDisks
    }
}
