//! PORT OF go-src/cmd/erasure-common.go (84 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use rand::seq::SliceRandom;

/// Copies of the failures held in `errs` for a second owner: each failure moves behind a `Shared` that stays in `errs`
/// and backs the returned copy as well (`anyhow::Error` is not `Clone`).
pub fn shareErrs(errs: &mut [Option<Error>]) -> Vec<Option<Error>> {
    errs.iter_mut().map(shareErr).collect()
}

/// A copy of the failure in `slot` (which keeps its own), see [`shareErrs`].
pub fn shareErr(slot: &mut Option<Error>) -> Option<Error> {
    slot.take().map(|e| {
        let shared = s3lite_errkit::Shared::new(e);
        *slot = Some(shared.error());
        shared.error()
    })
}

impl erasureObjects {
    pub async fn getOnlineDisks(&self) -> Vec<Arc<dyn StorageAPI>> {
        let mut newDisks: Vec<Arc<dyn StorageAPI>> = Vec::new();
        let disks = (self.getDisks)();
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
                let di = disks[i].as_ref().unwrap().DiskInfo(&Ctx::background(), DiskInfoOptions::default()).await;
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
        perm.shuffle(&mut rand::rng());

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
        perm.shuffle(&mut rand::rng());
        for i in perm {
            if disks[i].is_some() && disks[i].as_ref().unwrap().IsLocal() {
                newDisks.push(disks[i].clone().unwrap());
            }
        }
        newDisks
    }
}
