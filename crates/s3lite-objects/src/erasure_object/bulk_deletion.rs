use crate::prelude::*;
use crate::*;
use crate::prelude::HashMap;
use crate::erasure_object::info_version::g14_ignored_targets;
use crate::erasure_object::delete_version::{dedup_versions, delete_versions_on_disk, deleted_object, is_version_or_object_not_found, version_to_delete};
use crate::erasure_object::disks::Disks;

// A bulk delete: the versions to delete grouped by object name, the outcome reported per request entry.
pub(super) struct BulkDeletion<'a> {
    pub(super) bucket: &'a str,
    pub(super) objects: &'a [ObjectToDelete],
    pub(super) deleted: Vec<DeletedObject>,
    pub(super) entries: Vec<FileInfoVersions>,
}

impl<'a> BulkDeletion<'a> {
pub(super) fn plan(bucket: &'a str, objects: &'a [ObjectToDelete], options: &ObjectOptions) -> Self {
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
    pub(super) async fn delete_on_disks(&self, disks: &Disks) -> Vec<Vec<Option<Error>>> {
        futures::future::join_all(disks.iter().map(|disk| delete_versions_on_disk(disk, self.bucket, &self.entries, self.objects.len()))).await
    }

// Reduce the errors of the drives to the outcome of each object.
    pub(super) fn reduce(&mut self, mut disk_results: Vec<Vec<Option<Error>>>, write_quorum: i64) -> Vec<Option<Error>> {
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
