//! PORT OF go-src/cmd/erasure-version-purge.go (87 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;

impl ErasureObjects {
    // confirmVersionAbsent is a read-only proof for an already-missing purge.
    // Read quorum (or a synthesized NotFound) cannot acknowledge a write. Do not
    // delete here: unreadable minority copies may carry retention we cannot check.
    // The caller holds the object lock. This function never heals or enqueues work.
    pub(crate) async fn confirm_version_absent(&self, ctx: &Ctx, bucket: &str, object: &str, version_id: &str) -> (bool, Option<Error>) {
        let er = self;
        let disks = er.get_disks();
        let (_, errs) = read_all_file_info(ctx, &disks, &VersionSource { origbucket: "", bucket: bucket, object: object, version_id: version_id, read_data: false, healing: false }).await;
        let mut absent = 0;
        for err in errs.iter().flatten() {
            if s3lite_errkit::has(err, &StorageError::FileNotFound) || s3lite_errkit::has(err, &StorageError::FileVersionNotFound) {
                absent += 1;
            }
        }
        if absent < disks.len() / 2 + 1 {
            return (false, Some(InsufficientWriteQuorum::default().into()));
        }
        (absent == disks.len(), None)
    }

    // checkPurgeAbsent schedules recovery explicitly, outside the read-only proof.
    pub(crate) async fn check_purge_absent(&self, ctx: &Ctx, bucket: &str, object: &str, version_id: &str) -> Result<()> {
        let er = self;
        let (all_absent, error) = er.confirm_version_absent(ctx, bucket, object, version_id).await;
        if !all_absent {
            er.add_partial(bucket, object, version_id);
        }
        error.map_or(Ok(()), Err)
    }
}

impl ErasureServerPools {
    pub(crate) async fn check_purge_absent(&self, ctx: &Ctx, bucket: &str, object: &str, version_id: &str) -> Result<()> {
        let z = self;
        for pool in &z.server_pools {
            pool.get_hashed_set(object).check_purge_absent(ctx, bucket, object, version_id).await?;
        }
        Ok(())
    }
}
