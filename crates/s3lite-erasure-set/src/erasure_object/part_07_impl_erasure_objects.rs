use std::sync::Arc;
use s3lite_types::reloc::usage::DeleteMarkerMTime;
use s3lite_types::cmd::DeleteOptions;
use s3lite_types::reloc::usage::DeletedObject;
use s3lite_service_core::cmd::ErasureObjects;
use s3lite_service_core::cmd::Error;
use s3lite_types::cmd::FileInfo;
use s3lite_types::cmd::FileInfoVersions;
use std::collections::HashMap;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::reloc::usage::ObjectToDelete;
use s3lite_service_core::cmd::Result;
use s3lite_types::cmd::StorageError;
use s3lite_service_core::cmd::apply;
use s3lite_erasure_sets::audit_object_erasure_set;
use s3lite_service_core::cmd::err_delete_all_unsupported;
use crate::g14_ignored_targets;
use s3lite_types::cmd::is_err_object_not_found;
use s3lite_types::cmd::is_err_version_not_found;
use s3lite_types::reloc::misc::must_get_uuid;
use s3lite_erasure::cmd::reduce_write_quorum_errs;
use s3lite_types::cmd::to_object_err;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_kernel::pkg::sync::errgroup;
use futures::FutureExt;
use futures::future::BoxFuture;

type Disks = [Option<Arc<dyn StorageAPI>>];

// Assume (N/2 + 1) quorum for Delete()
// this is a theoretical assumption such that
// for delete's we do not need to honor storage
// class for objects that have reduced quorum
// due to storage class - this only needs to be honored
// for Read() requests alone that we already do.
fn delete_quorum(disks: &Disks) -> i64 {
    disks.len() as i64 / 2 + 1
}

fn is_version_or_object_not_found(error: &Error) -> bool {
    is_err_version_not_found(error) || is_err_object_not_found(error)
}

// One version delete or delete marker creation, applied to the drives of the set.
#[derive(Clone)]
struct VersionDeletion {
    bucket: String,
    object: String,
    file_info: FileInfo,
    force_del_marker: bool,
    purge: bool,
}

impl VersionDeletion {
    async fn apply(self, disk: Option<Arc<dyn StorageAPI>>) -> Result<()> {
        let Some(disk) = disk else {
            return Err(anyhow::Error::new(StorageError::DiskNotFound));
        };
        let options = DeleteVersionOpts { force_del_marker: self.force_del_marker, opts: DeleteOptions::default() };
        let result = disk.delete_version(&GLOBAL_CONTEXT, StoragePath::new(self.bucket, self.object), self.file_info, options).await;
        // Physical removal and reliable already-absent replies are the same
        // outcome. Creation and metadata updates must not use this quorum.
        match result {
            Err(error) if self.purge && Self::is_already_absent(&error) => Ok(()),
            other => other,
        }
    }

    fn is_already_absent(error: &Error) -> bool {
        let message = error.to_string();
        message == StorageError::FileNotFound.to_string() || message == StorageError::FileVersionNotFound.to_string()
    }
}

// Removes a directory tree on one drive; a missing drive is not an error of the delete itself.
async fn delete_tree(disk: Option<Arc<dyn StorageAPI>>, bucket: String, path: String, immediate: bool) -> Result<()> {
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
fn version_to_delete(object: &ObjectToDelete, index: usize, options: &ObjectOptions) -> FileInfo {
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

fn deleted_object(version: &FileInfo) -> DeletedObject {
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
fn dedup_versions(versions_by_name: HashMap<String, FileInfoVersions>) -> Vec<FileInfoVersions> {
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
async fn delete_versions_on_disk(disk: &Option<Arc<dyn StorageAPI>>, bucket: &str, entries: &[FileInfoVersions], object_count: usize) -> Vec<Option<Error>> {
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

// A bulk delete: the versions to delete grouped by object name, the outcome reported per request entry.
struct BulkDeletion<'a> {
    bucket: &'a str,
    objects: &'a [ObjectToDelete],
    deleted: Vec<DeletedObject>,
    entries: Vec<FileInfoVersions>,
}

impl<'a> BulkDeletion<'a> {
    fn plan(bucket: &'a str, objects: &'a [ObjectToDelete], options: &ObjectOptions) -> Self {
        let mut deleted = Vec::with_capacity(objects.len());
        let mut versions_by_name: HashMap<String, FileInfoVersions> = HashMap::with_capacity(objects.len());
        for (index, object) in objects.iter().enumerate() {
            // Construct the FileInfo data that needs to be preserved on the disk.
            let version = version_to_delete(object, index, options);
            deleted.push(deleted_object(&version));
            // De-dup same object name to collect multiple versions for same object.
            let entry = versions_by_name.entry(object.object_name.clone()).or_insert_with(|| FileInfoVersions { name: version.name.clone(), ..Default::default() });
            entry.versions.push(version);
        }
        BulkDeletion { bucket, objects, deleted, entries: dedup_versions(versions_by_name) }
    }

    // Remove versions in bulk for each disk
    async fn delete_on_disks(&self, disks: &Disks) -> Vec<Vec<Option<Error>>> {
        futures::future::join_all(disks.iter().map(|disk| delete_versions_on_disk(disk, self.bucket, &self.entries, self.objects.len()))).await
    }

    // Reduce the errors of the drives to the outcome of each object.
    fn reduce(&mut self, mut disk_results: Vec<Vec<Option<Error>>>, write_quorum: i64) -> Vec<Option<Error>> {
        let mut errors = Vec::with_capacity(self.objects.len());
        for (index, object) in self.objects.iter().enumerate() {
            // delObjErrs[i] is not nil when disks[i] is also not nil
            let mut disk_errors: Vec<Option<Error>> = disk_results.iter_mut().map(|results| results.get_mut(index).and_then(Option::take)).collect();
            let reduced = reduce_write_quorum_errs(&GLOBAL_CONTEXT, &mut disk_errors, &g14_ignored_targets(), write_quorum);
            let deleted = &mut self.deleted[index];
            let outcome = match reduced {
                None => {
                    deleted.found = true;
                    None
                }
                Some(error) if is_version_or_object_not_found(&error) && !deleted.delete_marker => None,
                failed => failed,
            };
            let mut names = vec![self.bucket, object.object_name.as_str()];
            if !object.version_id.is_empty() {
                names.push(&object.version_id);
            }
            errors.push(outcome.map(|error| to_object_err(error, &names)));
        }
        errors
    }
}

impl ErasureObjects {
    // Runs `action` on every disk in parallel and succeeds when `write_quorum` of them did.
    pub async fn on_all_disks<Action>(disks: &Disks, write_quorum: i64, action: Action) -> Result<()>
    where
        Action: Fn(Option<Arc<dyn StorageAPI>>) -> BoxFuture<'static, Result<()>>,
    {
        let group = errgroup::with_n_errs(disks.len());
        for (index, disk) in disks.iter().enumerate() {
            group.go(action(disk.clone()), index);
        }
        let mut errors = group.wait().await;
        // return errors if any during deletion
        match reduce_write_quorum_errs(&GLOBAL_CONTEXT, &mut errors, &g14_ignored_targets(), write_quorum) {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    pub async fn delete_object_version(&self, object: ObjectRef<'_>, file_info: &FileInfo, force_del_marker: bool, purge: bool) -> Result<()> {
        let disks = self.get_disks();
        let deletion = VersionDeletion { bucket: object.bucket.to_string(), object: object.object.to_string(), file_info: file_info.clone(), force_del_marker, purge };
        Self::on_all_disks(&disks, delete_quorum(&disks), |disk| deletion.clone().apply(disk).boxed()).await
    }

    // DeleteObjects deletes objects/versions in bulk, this function will still automatically split objects list
    // into smaller bulks if some object names are found to be duplicated in the delete list, splitting
    // into smaller bulks will avoid holding twice the write lock of the duplicated object names.
    pub async fn delete_objects(&self, bucket: &str, objects: &Vec<ObjectToDelete>, options: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        if options.delete_all_versions {
            return (vec![DeletedObject::default(); objects.len()], objects.iter().map(|_| Some(err_delete_all_unsupported())).collect());
        }
        if !options.no_audit_log {
            for object in objects.iter() {
                audit_object_erasure_set(&GLOBAL_CONTEXT, "DeleteObjects", &object.object_name, self);
            }
        }
        let storage_disks = self.get_disks();
        let mut deletion = BulkDeletion::plan(bucket, objects, &options);
        let disk_results = deletion.delete_on_disks(&storage_disks).await;
        let errors = deletion.reduce(disk_results, delete_quorum(&storage_disks));
        self.queue_failed_deletes(bucket, &deletion.deleted, &errors, &storage_disks);
        (deletion.deleted, errors)
    }

    // Check failed deletes across multiple objects
    fn queue_failed_deletes(&self, bucket: &str, deleted: &[DeletedObject], errors: &[Option<Error>], disks: &Vec<Option<Arc<dyn StorageAPI>>>) {
        for (object, error) in deleted.iter().zip(errors) {
            // This object errored, we should attempt a heal just in case; all other
            // direct versionId references we should ensure no dangling file is left over.
            if let Some(error) = error
                && !is_version_or_object_not_found(error)
            {
                self.add_partial(bucket, &object.object_name, &object.version_id);
                continue;
            }
            // Check if there is any offline disk and add it to the MRF list
            self.add_partial_if_offline(bucket, &object.object_name, &object.version_id, disks);
        }
    }

    pub async fn commit_rename_data_dir(&self, object: ObjectRef<'_>, data_dir: &str, online_disks: &Vec<Option<Arc<dyn StorageAPI>>>, write_quorum: isize) -> Result<()> {
        if data_dir.is_empty() {
            return Ok(());
        }
        let path = path_join(&[object.object, data_dir]);
        Self::on_all_disks(online_disks, write_quorum as i64, |disk| delete_tree(disk, object.bucket.to_string(), path.clone(), false).boxed()).await
    }

    pub async fn delete_prefix(&self, bucket: &str, prefix: &str) -> Result<()> {
        let disks = self.get_disks();
        Self::on_all_disks(&disks, delete_quorum(&disks), |disk| delete_tree(disk, bucket.to_string(), prefix.to_string(), true).boxed()).await
    }
}
