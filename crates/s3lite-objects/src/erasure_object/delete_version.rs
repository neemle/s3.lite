use crate::prelude::*;
use crate::*;
use crate::prelude::Arc;
use crate::prelude::HashMap;
use s3lite_time::Timestamp;
use crate::sio;
use crate::erasure_object::info_version::g14_ignored_targets;
use crate::erasure_object::disk_renames::DiskRenames;
use crate::erasure_object::disks::Disks;

#[cfg(test)]
#[path = "delete_version_tests.rs"]
mod delete_version_tests;

// Similar to rename but renames data from srcEntry to dstEntry at dataDir
pub async fn rename_data(disks: &Vec<Option<Arc<dyn StorageAPI>>>, rename: &RenameMove, metadata: &Vec<FileInfo>, write_quorum: isize) -> Result<(Vec<Option<Arc<dyn StorageAPI>>>, Vec<u8>, String)> {
    rename_data_if(disks, rename, metadata, write_quorum, |_| true).await
}

/// As `rename_data`, but the commit is also undone, with a write quorum error, when `accept` refuses the drives that renamed.
pub async fn rename_data_if(disks: &Vec<Option<Arc<dyn StorageAPI>>>, rename: &RenameMove, metadata: &Vec<FileInfo>, write_quorum: isize, accept: impl FnOnce(&[Option<Arc<dyn StorageAPI>>]) -> bool + Send) -> Result<(Vec<Option<Arc<dyn StorageAPI>>>, Vec<u8>, String)> {
    let write_quorum = write_quorum as i64;
    let free_version_id = must_get_uuid();
    let metadata: Vec<FileInfo> = metadata.iter().cloned().map(|mut file_info| {
        file_info.set_tier_free_version_id(&free_version_id);
        file_info
    }).collect();

    // Rename file on all underlying storage disks.
    let mut renames = DiskRenames::run(disks, rename, &metadata).await;

    let mut error = reduce_write_quorum_errs(&GLOBAL_CONTEXT, &mut renames.errs, &g14_ignored_targets(), write_quorum);
    if error.as_ref().is_some_and(|error| s3lite_errkit::has(error, &StorageError::CommitMetaMissing)) {
        // Commit metadata went missing on a quorum of drives; the write
        // did not commit. Return a 503 class error so clients retry
        // instead of treating the object as absent (404).
        error = Some(anyhow::Error::new(ErasureError::WriteQuorum));
    }
    // We can safely allow RenameData errors up to len(er.getDisks()) - writeQuorum
    // otherwise return failure.
    let renamed = eval_disks(disks, &renames.errs);
    if let Some(error) = error.or_else(|| (!accept(&renamed)).then(|| anyhow::Error::new(ErasureError::WriteQuorum))) {
        renames.undo(disks, &rename.dst, &metadata).await;
        return Err(error);
    }
    let versions = renames.common_versions(write_quorum);
    let data_dir = reduce_common_data_dir(&renames.data_dirs, write_quorum);
    Ok((renamed, versions, data_dir))
}

// Fills all the necessary metadata of the `xl.meta` of each disk, and sets an additional header as the data is inlined.
pub(super) fn stamp_inline_parts(parts_metadata: &mut [FileInfo], size: i64, mod_time: Timestamp, user_defined: &HashMap<String, String>) {
    for metadata in parts_metadata {
        metadata.size = size;
        metadata.fresh = true;
        metadata.mod_time = mod_time;
        metadata.metadata = user_defined.clone();
        metadata.set_inline_data();
    }
}

// The size of the object as the client sees it. For a compressed stream it stays unknown, otherwise it follows from the bytes written.
pub(super) fn logical_size(declared: i64, written: i64, file_info: &FileInfo, encrypted: bool) -> i64 {
    if declared >= 0 || file_info.is_compressed() {
        return declared;
    }
    if encrypted {
        return sio::decrypted_size(written as u64).map_or(declared, |size| size as i64);
    }
    written
}

// Assume (N/2 + 1) quorum for Delete()
// this is a theoretical assumption such that
// for delete's we do not need to honor storage
// class for objects that have reduced quorum
// due to storage class - this only needs to be honored
// for Read() requests alone that we already do.
pub(super) fn delete_quorum(disks: &Disks) -> i64 {
    disks.len() as i64 / 2 + 1
}

pub(super) fn is_version_or_object_not_found(error: &Error) -> bool {
    is_err_version_not_found(error) || is_err_object_not_found(error)
}

// Removes a directory tree on one drive; a missing drive is not an error of the delete itself.
pub(super) async fn delete_tree(disk: Option<Arc<dyn StorageAPI>>, bucket: String, path: String, immediate: bool) -> Result<()> {
    let Some(disk) = disk else {
        return Ok(());
    };
    disk.delete(&GLOBAL_CONTEXT, bucket, path, DeleteOptions { recursive: true, immediate, ..Default::default() }).await
}

// A retry after partial physical deletion may mix removals with already-absent replies.
// Both prove the desired outcome. Marker creation and replication-state updates still
// require successful writes; absence cannot acknowledge those operations.
fn is_physical_removal(version: &FileInfo) -> bool {
    let replication = &version.replication_state;
    !(version.deleted || version.mark_deleted || !replication.replication_status_internal.is_empty()
        || !replication.version_purge_status_internal.is_empty() || !replication.replica_status.empty())
}

// The FileInfo to delete for one entry of a bulk delete.
pub(super) fn version_to_delete(object: &ObjectToDelete, index: usize, options: &ObjectOptions) -> FileInfo {
    let mut version = FileInfo {
        name: object.object_name.clone(),
        version_id: object.version_id.clone(),
        replication_state: object.replication_state(),
        // save the index to set correct error at this index.
        idx: index as isize,
        ..Default::default()
    };
    version.set_tier_free_version_id(&must_get_uuid());
    // VersionID is not set means delete is not specific about
    // any version, look for if the bucket is versioned or not.
    if !object.version_id.is_empty() {
        return version;
    }
    // s3.lite extension to bucket version configuration
    let versioned = options.prefix_enabled_fn.as_ref().map_or(options.versioned, |enabled| enabled(&object.object_name));
    if versioned || options.version_suspended {
        // Bucket is versioned and no version was explicitly
        // mentioned for deletes, create a delete marker instead.
        version.mod_time = utc_now();
        version.deleted = true;
        // Versioning suspended means that we add a `null` version
        // delete marker, if not add a new version for this delete
        // marker.
        if versioned {
            version.version_id = must_get_uuid();
        }
    }
    version
}

pub(super) fn deleted_object(version: &FileInfo) -> DeletedObject {
    if version.deleted {
        return DeletedObject {
            delete_marker: true,
            delete_marker_version_id: version.version_id.clone(),
            delete_marker_m_time: DeleteMarkerMTime { time: Some(version.mod_time) },
            object_name: version.name.clone(),
            replication_state: version.replication_state.clone(),
            ..Default::default()
        };
    }
    DeletedObject {
        object_name: version.name.clone(),
        version_id: version.version_id.clone(),
        replication_state: version.replication_state.clone(),
        ..Default::default()
    }
}

// Removal of existing versions and adding a delete marker in the same
// request is supported. At the same time, we cannot allow adding
// two delete markers on top of any object. To avoid this situation,
// we will sort deletions to execute existing deletion first,
// then add only one delete marker if requested
pub(super) fn dedup_versions(versions_by_name: HashMap<String, FileInfoVersions>) -> Vec<FileInfoVersions> {
    let mut deduplicated: Vec<FileInfoVersions> = versions_by_name.into_values().collect();
    for entry in deduplicated.iter_mut() {
        entry.versions.sort_by_key(|version| version.deleted); // stable: !Deleted first
        if let Some(index) = entry.versions.iter().position(|version| version.deleted) {
            entry.versions.truncate(index + 1);
        }
    }
    deduplicated
}

// Deletes the versions of one entry on one drive; the result holds the error of each object of the request.
pub(super) async fn delete_versions_on_disk(disk: &Option<Arc<dyn StorageAPI>>, bucket: &str, entries: &[FileInfoVersions], object_count: usize) -> Vec<Option<Error>> {
    let Some(disk) = disk else {
        return (0..object_count).map(|_| Some(anyhow::Error::new(StorageError::DiskNotFound))).collect();
    };
    let mut results: Vec<Option<Error>> = (0..object_count).map(|_| None).collect();
    let errors = disk.delete_versions(&GLOBAL_CONTEXT, bucket.to_string(), entries.to_vec(), DeleteOptions::default()).await;
    for (entry, error) in entries.iter().zip(errors) {
        let Some(error) = error else {
            continue;
        };
        let absent = s3lite_errkit::has(&error, &StorageError::FileNotFound) || s3lite_errkit::has(&error, &StorageError::FileVersionNotFound);
        if absent && entry.versions.iter().all(is_physical_removal) {
            continue;
        }
        let shared = s3lite_errkit::Shared::new(error);
        for version in entry.versions.iter() {
            results[version.idx as usize] = Some(shared.error());
        }
    }
    results
}

pub(super) fn lifecycle_not_applicable() -> Error {
    anyhow::Error::new(LifecycleError::LifecycleNotApplicable)
}
// The error of an object that is absent: of a version when one was asked for.
pub(super) fn absent_error(version_id: &str) -> Error {
    if version_id.is_empty() {
        return anyhow::Error::new(StorageError::FileNotFound);
    }
    anyhow::Error::new(StorageError::FileVersionNotFound)
}
