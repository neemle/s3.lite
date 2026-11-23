use crate::prelude::*;
use crate::*;
use crate::prelude::Arc;
use crate::prelude::HashMap;
use crate::admin_types;
use s3lite_ctx::Ctx;
use crate::erasure_healing::heal_meta_error::HealMetaError;
use crate::erasure_healing::dangling_evidence::DanglingEvidence;

// err == sentinel (Go error identity comparison)
pub fn error_equals(err: &Option<Error>, sentinel: &dyn s3lite_errkit::ErrMatch) -> bool {
    match err {
        Some(error) => sentinel.matches(error),
        None => false,
    }
}

// Only heal on disks where we are sure that healing is needed. We can expand
// this list as and when we figure out more errors can be added to this list safely.
// The reason is `erErr` itself when it is set (the caller already holds it); only the metadata reasons are new.
pub fn should_heal_object_on_disk(er_err: Option<&Error>, parts_errs: &[i32], metadata: &FileInfo, latest_meta: &FileInfo) -> (bool, bool, Option<Error>) {
    if let Some(error) = er_err {
        let is_lost = [StorageError::FileNotFound, StorageError::FileVersionNotFound, StorageError::FileCorrupt].iter().any(|lost| s3lite_errkit::has(error, lost));
        return (is_lost, is_lost, None);
    }
    if metadata.xlv1 {
        // Legacy means heal always
        // always check first.
        return (true, true, Some(anyhow::Error::new(HealMetaError::LegacyXLMeta)));
    }
    if !latest_meta.equals(metadata) {
        return (true, true, Some(anyhow::Error::new(HealMetaError::OutdatedXLMeta)));
    }
    if !metadata.deleted && !metadata.is_remote() {
        // If xl.meta was read fine but there may be problem with the part.N files.
        if let Some(reason) = parts_errs.iter().find_map(|part_err| HealMetaError::of_part(*part_err)) {
            return (true, false, Some(anyhow::Error::new(reason)));
        }
    }
    (false, false, None)
}

pub fn object_err_to_drive_state(reason: Option<&Error>) -> String {
    match reason {
        None => admin_types::DRIVE_STATE_OK.to_string(),
        Some(reason) => {
            if is_err(reason, &[&StorageError::DiskNotFound]) {
                admin_types::DRIVE_STATE_OFFLINE.to_string()
            } else if is_err(reason, &[&StorageError::FileNotFound, &StorageError::FileVersionNotFound, &StorageError::VolumeNotFound, &HealMetaError::PartMissing, &HealMetaError::OutdatedXLMeta, &HealMetaError::LegacyXLMeta]) {
                admin_types::DRIVE_STATE_MISSING.to_string()
            } else if is_err(reason, &[&StorageError::FileCorrupt, &HealMetaError::PartCorrupt]) {
                admin_types::DRIVE_STATE_CORRUPT.to_string()
            } else {
                format!("{} ({})", admin_types::DRIVE_STATE_UNKNOWN, reason.to_string())
            }
        }
    }
}

// Stat all directories.
pub async fn stat_all_dirs(ctx: &Ctx, storage_disks: &[Option<Arc<dyn StorageAPI>>], bucket: &str, prefix: &str) -> Vec<Option<Error>> {
    // TODO(port): Go uses errgroup.WithNErrs + g.Go; emulated with join_all
    let mut futs = Vec::with_capacity(storage_disks.len());
    for (index, disk) in storage_disks.iter().enumerate() {
        futs.push(async move {
            if disk.is_none() {
                return None;
            }
            let entries = match storage_disks[index].as_ref().unwrap().list_dir(ctx, "".to_string(), StoragePath::new(bucket.to_string(), prefix.to_string()), 1).await {
                Ok(entries) => entries,
                Err(err) => return Some(err),
            };
            if !entries.is_empty() {
                return Some(StorageError::VolumeNotEmpty.into());
            }
            None
        });
    }

    futures::future::join_all(futs).await
}

pub fn is_all_volume_not_found(errs: &[Option<Error>]) -> bool {
    count_errs(errs, Some(&StorageError::VolumeNotFound)) as usize == errs.len()
}

// isAllNotFound will return if any element of the error slice is not
// StorageError::FileNotFound, StorageError::FileVersionNotFound or StorageError::VolumeNotFound.
// A 0 length slice will always return false.
pub fn is_all_not_found(errs: &[Option<Error>]) -> bool {
    for err in errs {
        if let Some(err) = err {
            let message = err.to_string();
            if message == StorageError::FileNotFound.to_string() || message == StorageError::VolumeNotFound.to_string() || message == StorageError::FileVersionNotFound.to_string() {
                continue;
            }
        }
        return false;
    }
    !errs.is_empty()
}

// ObjectDir is considered dangling/corrupted if any only
// if total disks - a combination of corrupted and missing
// files is lesser than N/2+1 number of disks.
// If no files were found false will be returned.
pub fn is_object_dir_dangling(errs: &[Option<Error>]) -> bool {
    let mut found: i64 = 0;
    let mut not_found: i64 = 0;
    let mut found_not_empty: i64 = 0;
    let mut other_found: i64 = 0;
    for read_err in errs {
        if read_err.is_none() {
            found += 1;
        } else if error_equals(read_err, &StorageError::FileNotFound) || error_equals(read_err, &StorageError::VolumeNotFound) {
            not_found += 1;
        } else if error_equals(read_err, &StorageError::VolumeNotEmpty) {
            found_not_empty += 1;
        } else {
            other_found += 1;
        }
    }
    found = found + found_not_empty + other_found;
    found < not_found && found > 0
}

pub fn dangling_meta_errs_count(cerrs: &[Option<Error>]) -> (i64, i64) {
    let mut not_found_count: i64 = 0;
    let mut non_actionable_count: i64 = 0;
    for read_err in cerrs {
        let Some(read_err) = read_err else { continue };
        if s3lite_errkit::has(read_err, &StorageError::FileNotFound) || s3lite_errkit::has(read_err, &StorageError::FileVersionNotFound) {
            not_found_count += 1;
        } else {
            // All other errors are non-actionable
            non_actionable_count += 1;
        }
    }
    (not_found_count, non_actionable_count)
}

pub fn dangling_part_errs_count(results: &[i32]) -> (i64, i64) {
    let mut not_found_count: i64 = 0;
    let mut non_actionable_count: i64 = 0;
    for part_result in results {
        if *part_result == CHECK_PART_SUCCESS {
            continue;
        } else if *part_result == CHECK_PART_FILE_NOT_FOUND {
            not_found_count += 1;
        } else {
            // All other errors are non-actionable
            non_actionable_count += 1;
        }
    }
    (not_found_count, non_actionable_count)
}

// Object is considered dangling/corrupted if and only
// if total disks - a combination of corrupted and missing
// files is lesser than number of data blocks.
pub fn is_object_dangling(meta_arr: &[FileInfo], errs: &[Option<Error>], data_errs_by_part: &HashMap<usize, Vec<i32>>) -> (FileInfo, bool) {
    let valid_meta = meta_arr.iter().find(|meta| meta.is_valid()).cloned().unwrap_or_default();
    let is_dangling = DanglingEvidence::gather(meta_arr, errs, data_errs_by_part).is_dangling(&valid_meta);
    (valid_meta, is_dangling)
}
