use crate::prelude::*;
use crate::*;
use crate::internal::http as xhttp;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ctx::Ctx;
use crate::internal::bucket::lifecycle;
use s3lite_ports::ports::locking::RWLocker;
use crate::restore_stage::constants::{RESTORE_INLINE_KEY, RESTORE_OWNER_PREFIX};
use crate::restore_stage::restore_stage::RestoreStage;
use crate::restore_stage::restore_lock_fn::RestoreLockFn;
use crate::restore_stage::restore_hooks::RestoreHooks;

// restoreOwnerResource is the name of the restore lock of a version. Bucket
// names hold no slash, object names no ".." element, and the version ID has
// a fixed form, so the name is unambiguous.
pub fn restore_owner_resource(bucket: &str, object: &str, version_id: &str) -> String {
    path_join(&[RESTORE_OWNER_PREFIX, bucket, object, &restore_version_id(version_id)])
}

// restoreSameContent reports whether two reads of a version name the same
// encoded bytes, laid out the same way: the version, its tier copy, its parts
// and its erasure layout. The tier copy is never rewritten under the same
// name and remote version, so these decide the bytes. Every other field, such
// as tags, Object Lock, replication state or a rewrapped object key, is taken
// from the version as the commit reads it.
pub fn restore_same_content(first: &FileInfo, second: &FileInfo) -> bool {
    if first.version_id != second.version_id || first.deleted || second.deleted || first.mod_time != second.mod_time ||
        first.metadata.get("etag").cloned().unwrap_or_default() != second.metadata.get("etag").cloned().unwrap_or_default() || first.size != second.size ||
        first.transition_status != lifecycle::TRANSITION_COMPLETE || second.transition_status != lifecycle::TRANSITION_COMPLETE ||
        first.transition_tier != second.transition_tier || first.transitioned_obj_name != second.transitioned_obj_name ||
        first.transition_version_id != second.transition_version_id {
        return false;
    }
    let same_parts = first.parts.len() == second.parts.len() && first.parts.iter().zip(&second.parts).all(|(left, right)| left.number == right.number && left.size == right.size);
    let (left, right) = (&first.erasure, &second.erasure);
    same_parts && left.algorithm == right.algorithm && left.data_blocks == right.data_blocks && left.parity_blocks == right.parity_blocks &&
        left.block_size == right.block_size && left.distribution == right.distribution
}

//// Whether the distribution names every slot of a set of `drive_count` drives once.
pub fn distribution_covers(distribution: &[usize], drive_count: usize) -> bool {
    let mut seen = vec![false; drive_count];
    distribution.len() == drive_count && distribution.iter().all(|slot| (1..=drive_count).contains(slot) && !std::mem::replace(&mut seen[slot - 1], true))
}

/// Checks that the transitioned version can be restored: its parts add up and its erasure layout fits the set.
pub fn check_stageable(file_info: &FileInfo, drive_count: usize, bucket: &str, object: &str) -> Result<()> {
    let total_size: i64 = file_info.parts.iter().map(|part| part.size).sum();
    if file_info.transition_status != lifecycle::TRANSITION_COMPLETE || file_info.parts.is_empty() || total_size != file_info.size ||
        !distribution_covers(&file_info.erasure.distribution, drive_count) {
        return Err(InvalidObjectState { bucket: bucket.to_string(), object: object.to_string(), ..Default::default() }.into());
    }
    Ok(())
}

/// Drops the drives whose writer failed.
pub(super) fn drop_failed_slots(slots: &mut [Option<Arc<dyn StorageAPI>>], writers: &[Option<ShardWriter>]) {
    for (slot, writer) in slots.iter_mut().zip(writers) {
        if writer.is_none() {
            *slot = None;
        }
    }
}

/// Checks that the drive holds every staged part of the version.
pub(super) async fn check_staged_drive(disk: Arc<dyn StorageAPI>, ctx: Ctx, tmp_volume: String, tmp_id: String, check: FileInfo) -> Result<()> {
    let response = disk.check_parts(&ctx, tmp_volume, tmp_id, check).await?;
    if response.results.iter().any(|result| *result != CHECK_PART_SUCCESS) {
        return Err(StorageError::FileCorrupt.into());
    }
    Ok(())
}

// fileInfoRevision is the revision the entry that writing fi creates has, as readRestoreGeneration and the convergence identify the entries
// they read. versionRevision normalizes the time-derived UsesDataDir flag;
// the stored data directory and restore metadata still have to match.
pub fn file_info_revision(file_info: &FileInfo) -> Result<RevisionKey> {
    let mut written = XlMetaV2::default();
    // The steps chain: a failure of any is the one failure, without an arm of its own.
    written.add_version(file_info.clone()).and_then(|()| written.append_to(Vec::new())).and_then(|buffer| {
        let mut read = XlMetaV2::default();
        // The entry that was just written is the only version of the buffer.
        read.load(&buffer).map(|_| version_revision(&read.versions[0], read.meta_v))
    })
}

// restorePublished is the entry a commit publishes on the drive in slot s:
// the version as the commit read it on that drive, with the staged data
// directory and a completed restore. Restore fields are written alike on
// every drive: the request POST recorded, or for a direct caller the one
// the authoritative generation auth holds.
pub fn restore_published(base: &FileInfo, auth: &FileInfo, state: &RestoreStage, slot: usize) -> FileInfo {
    let mut file_info = base.clone();
    file_info.metadata = base.metadata.clone();
    for field_key in RESTORE_FIELD_KEYS.iter() {
        file_info.metadata.remove(*field_key);
    }
    // An earlier restore may have inlined the data, and expiring that copy
    // leaves the inline marker behind; this copy lives in its data directory.
    file_info.metadata.remove(RESTORE_INLINE_KEY);
    file_info.metadata.insert(xhttp::AMZ_RESTORE.to_string(), completed_restore_obj(state.expiry).string());
    if state.request {
        file_info.metadata.insert(xhttp::AMZ_RESTORE_EXPIRY_DAYS.to_string(), state.days.to_string());
        file_info.metadata.insert(xhttp::AMZ_RESTORE_REQUEST_DATE.to_string(), state.date.clone());
    } else {
        for field_key in [xhttp::AMZ_RESTORE_EXPIRY_DAYS, xhttp::AMZ_RESTORE_REQUEST_DATE] {
            if let Some(value) = auth.metadata.get(field_key) {
                file_info.metadata.insert(field_key.to_string(), value.clone());
            }
        }
    }
    file_info.data_dir = state.data_dir.clone();
    file_info.data = Default::default();
    file_info.parts = base.parts.clone();
    file_info.erasure.index = (slot + 1) as _;
    // The staged parts use the default streaming bitrot algorithm.
    file_info.erasure.checksums = Default::default();
    file_info
}

// restoreUnrestored is the entry a convergence writes on the drive in slot s:
// the version as the commit read it, with no restore fields, so that its tier
// copy serves reads again and a later POST can restore it.
pub fn restore_unrestored(base: &FileInfo, slot: usize) -> FileInfo {
    let mut file_info = base.clone();
    file_info.metadata = base.metadata.clone();
    for field_key in RESTORE_FIELD_KEYS.iter() {
        file_info.metadata.remove(*field_key);
    }
    file_info.metadata.remove(RESTORE_INLINE_KEY);
    file_info.data = Default::default();
    file_info.erasure.index = (slot + 1) as _;
    file_info
}

/// A hook that takes the lock `new_lock` makes, waiting for it as long as `timeout` says, and returns its release.
pub fn restore_lock_fn(new_lock: impl Fn() -> Arc<dyn RWLocker> + Send + Sync + 'static, timeout: Arc<DynamicTimeout>) -> RestoreLockFn {
    Arc::new(move |ctx: Ctx| {
        let (lock, timeout) = (new_lock(), timeout.clone());
        Box::pin(async move {
            let lock_context = lock.get_lock(&ctx, &timeout).await?;
            let lock_context_to_release = lock_context.clone();
            Ok((lock_context, Box::new(move || lock.unlock_exclusive(lock_context_to_release)) as Box<dyn FnOnce() + Send>))
        })
    })
}

// restoreAbandon clears the marker of an attempt that published nothing,
// unless another attempt owns the version. A not-found error may come from the
// tier rather than from the version, and the clear checks the marker's owner
// and finds nothing to do for a version that is gone, so it runs then too.
pub fn restore_abandon(error: Error, hooks: &RestoreHooks) -> Result<()> {
    if s3lite_errkit::has(&error, &RestoreError::RestoreSuperseded) {
        return Err(error);
    }
    (hooks.clear)();
    Err(error)
}
