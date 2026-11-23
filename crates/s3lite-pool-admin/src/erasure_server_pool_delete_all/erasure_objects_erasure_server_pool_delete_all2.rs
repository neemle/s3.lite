use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool_delete_all::constants::DELETE_ALL_RETRIES;
use crate::erasure_server_pool_delete_all::copies_delete::delete_version_on_drives;

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsErasureServerPoolDeleteAll2 {
    // purgeVersion physically removes the version versionID of object from
    // disks, the drives of the set that deleteAllDrives checked: no delete
    // marker, no replication state, no free version. A drive that does not hold
    // the version counts as done, so that a retry is idempotent. When the delete
    // reaches its write quorum but fails on some drives, it is repeated on those
    // while the caller still holds the object lock; what remains is left to
    // heal. The caller holds the object lock.
    async fn purge_version(&self, ctx: &Ctx, object: ObjectRef<'_>, version_id: &str, disks: &[Option<Arc<dyn StorageAPI>>]) -> Result<()>;
}

impl ErasureObjectsErasureServerPoolDeleteAll2 for ErasureObjects {
    // purgeVersion physically removes the version versionID of object from
    // disks, the drives of the set that deleteAllDrives checked: no delete
    // marker, no replication state, no free version. A drive that does not hold
    // the version counts as done, so that a retry is idempotent. When the delete
    // reaches its write quorum but fails on some drives, it is repeated on those
    // while the caller still holds the object lock; what remains is left to
    // heal. The caller holds the object lock.
    async fn purge_version(&self, ctx: &Ctx, object: ObjectRef<'_>, version_id: &str, disks: &[Option<Arc<dyn StorageAPI>>]) -> Result<()> {
        let write_quorum = disks.len() / 2 + 1;
        let mut file_info = FileInfo { name: object.object.to_string(), version_id: version_id.to_string(), ..Default::default() };
        // The purge checked that no drive it deletes on holds a transitioned
        // revision. A free version would hand a remote object to the tier
        // cleanup, so none is made.
        file_info.set_skip_tier_free_version();

        let mut errs: Vec<Option<Error>> = (0..disks.len()).map(|_| None).collect();
        for attempt in 0..=DELETE_ALL_RETRIES {
            let indexes: Vec<usize> = (0..disks.len()).filter(|&index| attempt == 0 || (errs[index].is_some() && disks[index].is_some())).collect();
            let results = delete_version_on_drives(ctx, object, &file_info, disks, &indexes).await;
            for (index, err) in indexes.into_iter().zip(results) {
                errs[index] = err;
            }
            if let Some(err) = reduce_write_quorum_errs(ctx, &mut errs, &OBJECT_OP_IGNORED_ERRS, write_quorum as i64) {
                self.add_partial(object.bucket, object.object, version_id);
                return Err(err);
            }
            if !errs.iter().any(std::option::Option::is_some) {
                return Ok(());
            }
            if !errs.iter().zip(disks).any(|(err, disk)| err.is_some() && disk.is_some()) {
                break;
            }
        }
        self.add_partial(object.bucket, object.object, version_id);
        Ok(())
    }
}
