use s3lite_types::cmd::{
    DeleteOptions, FileInfo, InsufficientReadQuorum, ObjectPartInfo, RQErrType,
    RQ_INCONSISTENT_META, RQ_INSUFFICIENT_ONLINE_DRIVES,
};
use s3lite_time::Timestamp;
use crate::cmd::erasure_healing_common::TIME_SENTINEL;
use crate::cmd::erasure_metadata_utils::{
    OBJECT_OP_IGNORED_ERRS, eval_disks, reduce_read_quorum_errs, reduce_write_quorum_errs,
};
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::storage::{StorageAPI, StoragePath};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::erasure_errors::ErasureError;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use s3lite_types::reloc::xl_consts::XL_STORAGE_FORMAT_FILE;
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::Arc;
use sha2::{Digest, Sha256};
use s3lite_ctx::Ctx;
use crate::internal::bucket::lifecycle;
use crate::internal::crypto;
use crate::cmd::erasure_metadata::meta_target::MetaTarget;

// Writes the `xl.meta` of an object to the disks of a set.
pub(super) struct MetaWriter<'a> {
    pub(super) ctx: &'a Ctx,
    pub(super) disks: &'a [Option<Arc<dyn StorageAPI>>],
    pub(super) target: MetaTarget<'a>,
}

impl MetaWriter<'_> {
// Writes `files[i]` to disk i in parallel; with `revert` a failed write quorum deletes what was written.
    pub(super) async fn write(&self, files: &[FileInfo], revert: bool) -> (Vec<Option<Arc<dyn StorageAPI>>>, Option<Error>) {
        // TODO(port): Go uses errgroup.WithNErrs + g.Go; emulated with join_all
        // Start writing `xl.meta` to all disks in parallel.
        let mut futs = Vec::with_capacity(self.disks.len());
        for index in 0..self.disks.len() {
            futs.push(self.write_one(index, files));
        }

        // Wait for all the routines.
        let mut m_errs: Vec<Option<Error>> = futures::future::join_all(futs).await;

        let err = reduce_write_quorum_errs(self.ctx, &mut m_errs, &OBJECT_OP_IGNORED_ERRS, self.target.quorum);
        if err.is_some() && revert {
            let written = self.disks.iter().zip(&m_errs).filter_map(|(disk, write_error)| disk.as_ref().filter(|_| write_error.is_none()));
            futures::future::join_all(written.map(|disk| self.revert_one(disk))).await; // ng.Wait()
        }

        (eval_disks(self.disks, &m_errs), err)
    }

async fn write_one(&self, index: usize, files: &[FileInfo]) -> Option<Error> {
        let Some(disk) = self.disks[index].as_ref() else {
            return Some(StorageError::DiskNotFound.into());
        };
        // Pick one FileInfo for a disk at index.
        let mut file_info = files[index].clone();
        file_info.erasure.index = index + 1;
        if file_info.is_valid() {
            return disk.write_metadata(self.ctx, self.target.origbucket.to_string(), StoragePath::new(self.target.bucket.to_string(), self.target.prefix.to_string()), file_info).await.err();
        }
        Some(StorageError::FileCorrupt.into())
    }

// Deletes the `xl.meta` just written to `disk`; a failure leaves it for the healer.
    async fn revert_one(&self, disk: &Arc<dyn StorageAPI>) {
        let path = path_join(&[self.target.prefix, XL_STORAGE_FORMAT_FILE]).to_string();
        let _ = disk.delete(self.ctx, self.target.bucket.to_string(), path, DeleteOptions { recursive: true, ..Default::default() }).await;
    }
}
