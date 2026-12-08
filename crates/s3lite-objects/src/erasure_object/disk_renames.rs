use crate::prelude::*;
use crate::*;
use crate::prelude::Arc;
use crate::prelude::Mutex;
use crate::pkg::sync::errgroup;
use crate::erasure_object::info_version::rename_on_disk;
use crate::erasure_object::disk_slots::DiskSlots;

// The outcome of renaming on all disks.
pub(super) struct DiskRenames {
    pub(super) errs: Vec<Option<Error>>,
    pub(super) versions: Vec<Vec<u8>>,
    pub(super) data_dirs: Vec<String>,
}

impl DiskRenames {
pub(super) async fn run(disks: &DiskSlots, rename: &RenameMove, metadata: &[FileInfo]) -> Self {
        let results: Arc<Mutex<Vec<(Vec<u8>, String)>>> = Arc::new(Mutex::new(vec![(Vec::new(), String::new()); disks.len()]));
        let group = errgroup::with_n_errs(disks.len());
        for (index, (disk, file_info)) in disks.iter().zip(metadata).enumerate() {
            let (disk, rename, file_info, results) = (disk.clone(), rename.clone(), file_info.clone(), results.clone());
            group.spawn(async move {
                results.lock().unwrap()[index] = rename_on_disk(disk, rename, file_info, index).await?;
                Ok::<(), Error>(())
            }, index);
        }
        // Wait for all renames to finish.
        let errs = group.wait().await;
        let (versions, data_dirs) = results.lock().unwrap().clone().into_iter().unzip();
        DiskRenames { errs, versions, data_dirs }
    }

// When we are going to return error, attempt to delete success
    // on some of the drives, if we cannot we do not have to notify
    // caller this dangling object will be now scheduled to be removed
    // via active healing.
    pub(super) async fn undo(&self, disks: &DiskSlots, destination: &StoragePath, metadata: &[FileInfo]) {
        let group = errgroup::with_n_errs(disks.len());
        for (index, disk) in disks.iter().enumerate().filter(|(index, _)| self.errs[*index].is_none()) {
            let (disk, destination, file_info) = (disk.clone(), destination.clone(), metadata[index].clone());
            let options = DeleteVersionOpts { force_del_marker: false, opts: DeleteOptions { undo_write: true, old_data_dir: self.data_dirs[index].clone(), ..Default::default() } };
            group.spawn(async move { disk.unwrap().delete_version(&GLOBAL_CONTEXT, destination, file_info, options).await }, index);
        }
        group.wait().await;
    }

// The version signature that the disks agree on, or the longest one of those that differ.
    pub(super) fn common_versions(&self, write_quorum: i64) -> Vec<u8> {
        let mut versions = reduce_common_versions(&self.versions, write_quorum);
        let differing = self.versions.iter().zip(&self.errs).find(|(disk_versions, error)| error.is_none() && **disk_versions != versions);
        if let Some((disk_versions, _)) = differing
            && disk_versions.len() > versions.len()
        {
            versions = disk_versions.clone();
        }
        versions
    }
}
