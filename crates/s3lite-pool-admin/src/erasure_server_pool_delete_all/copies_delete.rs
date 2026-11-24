use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use crate::erasure_server_pool_delete_all::delete_all_copy::DeleteAllCopy;
use crate::erasure_server_pool_delete_all::delete_all_version::DeleteAllVersion;
use crate::erasure_server_pool_delete_all::delete_all_writes::DeleteAllWrites;
use crate::erasure_server_pool_delete_all::delete_all_check::DeleteAllCheck;

// The copies of the versions that a pool holds. A write that cannot be ordered cannot be deleted in order.
fn pool_copies(pool: usize, versions: &[FileInfo], object: ObjectRef<'_>) -> Result<Vec<DeleteAllCopy>> {
    versions.iter().map(|file_info| {
        if file_info.mod_time.is_zero() {
            return Err(to_object_err(anyhow::Error::new(ErasureError::ReadQuorum), &[object.bucket, object.object]));
        }
        Ok(DeleteAllCopy { pool, fi: file_info.clone() })
    }).collect()
}

// The versions of the object in all pools, newest first, with the copies of each, from the history that each pool told.
pub(super) fn history_of(pool_versions: &[Vec<FileInfo>], object: ObjectRef<'_>) -> Result<Vec<DeleteAllVersion>> {
    let mut copies: Vec<DeleteAllCopy> = Vec::new();
    for (pool, versions) in pool_versions.iter().enumerate() {
        copies.extend(pool_copies(pool, versions, object)?);
    }
    // The order of lifecycleEventsAllPools and of reads.
    copies.sort_by(|left, right| right.fi.mod_time.cmp(&left.fi.mod_time));
    Ok(group_copies_by_version(copies))
}

// The copies, newest first, grouped by version ID in the order in which the versions first appear.
fn group_copies_by_version(copies: Vec<DeleteAllCopy>) -> Vec<DeleteAllVersion> {
    let mut positions: HashMap<String, usize> = HashMap::with_capacity(copies.len());
    let mut history: Vec<DeleteAllVersion> = Vec::new();
    for copy in copies {
        let id = delete_all_version_id(&copy.fi.version_id);
        if let Some(&position) = positions.get(&id) {
            history[position].copies.push(copy);
            continue;
        }
        positions.insert(id.clone(), history.len());
        history.push(DeleteAllVersion { id, copies: vec![copy] });
    }
    history
}

// deleteAllApproved reports whether history holds exactly the versions that
// the ILM evaluation approved, in the same order, the same writes chosen.
pub fn delete_all_approved(history: &[DeleteAllVersion], approved: &[ObjectInfo]) -> bool {
    if history.len() != approved.len() {
        return false;
    }
    for (version, want) in history.iter().zip(approved) {
        let got = version.copies[0].fi.to_object_info(&s3lite_types::cmd::NoDecrypter, "", "", false);
        if version.id != delete_all_version_id(&want.version_id) || got.mod_time != want.mod_time ||
            got.delete_marker != want.delete_marker || got.e_tag != want.e_tag || got.size != want.size {
            return false;
        }
    }
    true
}

// deleteAllRefuses returns why the purge must keep the key that holds the
// revision fi of an approved version: it is transitioned, whose remote
// object a later release hands to the tier cleanup, or, with Object Lock,
// protected by retention or a legal hold.
pub fn delete_all_refuses(ctx: &Ctx, bucket: &str, object: &str, file_info: &FileInfo, lock_enabled: bool) -> Result<()> {
    if file_info.delete_all_tier_refuses() {
        return Err(anyhow::Error::new(DeleteAllError::DeleteAllTiered));
    }
    if lock_enabled && enforce_retention_for_deletion(ctx, &file_info.to_object_info(&NoDecrypter, bucket, object, true)) {
        return Err(Error::new(ObjectLocked { bucket: bucket.to_string(), object: decode_dir_object(object), version_id: delete_all_version_id(&file_info.version_id), ..Default::default() }));
    }
    Ok(())
}

// Checks one revision that a drive holds.
pub(super) fn check_revision(check: DeleteAllCheck<'_>, file_info: &FileInfo, writes: &mut Option<DeleteAllWrites>) -> Result<()> {
    // A minority-drive or other-pool revision can be hidden by the
    // logical history merge. It still owns its remote object.
    if tier_refuses_delete_all(file_info.tier_free_version(), &file_info.transition_status, &file_info.transition_tier, &file_info.transitioned_obj_name) {
        return Err(anyhow::Error::new(DeleteAllError::DeleteAllTiered));
    }
    if file_info.tier_free_version() || !check.ids.contains(&delete_all_version_id(&file_info.version_id)) {
        return Ok(());
    }
    delete_all_refuses(check.ctx, check.object.bucket, check.object.object, file_info, check.lock_enabled)?;
    if let Some(writes) = writes {
        writes.add(file_info);
    }
    Ok(())
}

// Deletes the version on the drives at indexes, concurrently, and returns the failure of each of them.
// A drive without the version has nothing to delete.
// TODO(port): Go uses errgroup.WithNErrs + g.Go; emulated with join_all
pub(super) async fn delete_version_on_drives(ctx: &Ctx, object: ObjectRef<'_>, file_info: &FileInfo, disks: &[Option<Arc<dyn StorageAPI>>], indexes: &[usize]) -> Vec<Option<Error>> {
    futures::future::join_all(indexes.iter().map(|&index| async move {
        let Some(disk) = &disks[index] else {
            return Some(anyhow::Error::new(StorageError::DiskNotFound));
        };
        let path = StoragePath::new(object.bucket.to_string(), object.object.to_string());
        match disk.delete_version(ctx, path, file_info.clone(), DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions::default() }).await {
            Err(err) if !s3lite_errkit::has(&err, &StorageError::FileNotFound) && !s3lite_errkit::has(&err, &StorageError::FileVersionNotFound) => Some(err),
            _ => None,
        }
    })).await
}
