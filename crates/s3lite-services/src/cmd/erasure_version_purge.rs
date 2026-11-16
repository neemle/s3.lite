//! PORT OF go-src/cmd/erasure-version-purge.go (87 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::vendor::errors;
use crate::internal::bucket::replication;

impl erasureObjects {
    // confirmVersionAbsent is a read-only proof for an already-missing purge.
    // Read quorum (or a synthesized NotFound) cannot acknowledge a write. Do not
    // delete here: unreadable minority copies may carry retention we cannot check.
    // The caller holds the object lock. This function never heals or enqueues work.
    pub async fn confirmVersionAbsent(&self, ctx: &Ctx, bucket: &str, object: &str, versionID: &str) -> (bool, Option<Error>) {
        let er = self;
        let disks = er.getDisks();
        let (_, errs) = readAllFileInfo(ctx, &disks, "", bucket, object, versionID, false, false).await;
        let mut absent = 0;
        for err in &errs {
            if let Some(err) = err {
                if s3lite_errkit::has(err, &StorageError::FileNotFound) || s3lite_errkit::has(err, &StorageError::FileVersionNotFound) {
                    absent += 1;
                }
            }
        }
        if absent < disks.len() / 2 + 1 {
            return (false, Some(InsufficientWriteQuorum::default().into()));
        }
        (absent == disks.len(), None)
    }

    // checkPurgeAbsent schedules recovery explicitly, outside the read-only proof.
    pub async fn checkPurgeAbsent(&self, ctx: &Ctx, bucket: &str, object: &str, versionID: &str) -> Result<()> {
        let er = self;
        let (allAbsent, err) = er.confirmVersionAbsent(ctx, bucket, object, versionID).await;
        if !allAbsent {
            er.addPartial(bucket, object, versionID);
        }
        match err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

impl erasureServerPools {
    pub async fn checkPurgeAbsent(&self, ctx: &Ctx, bucket: &str, object: &str, versionID: &str) -> Result<()> {
        let z = self;
        for pool in &z.serverPools {
            pool.getHashedSet(object).checkPurgeAbsent(ctx, bucket, object, versionID).await?;
        }
        Ok(())
    }
}
