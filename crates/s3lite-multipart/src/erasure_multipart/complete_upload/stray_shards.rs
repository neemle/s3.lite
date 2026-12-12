use std::sync::Arc;
use crate::{GLOBAL_CONTEXT, ObjectPartInfo, StorageAPI};
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::erasure_multipart::complete_upload::disk_list::DiskList;
use crate::erasure_multipart::complete_upload::stored_upload::StoredUpload;
use crate::erasure_multipart::parts_quorum::same_upload;

/// The part files one drive holds of another upload of a part than the one the completion publishes, which a drive keeps
/// when it misses a retry. Such a shard passes its own checksum, so published beside the others it would be decoded with
/// them.
pub struct StrayShards {
    disk: Arc<dyn StorageAPI>,
    paths: Vec<String>,
}

impl StrayShards {
    /// The drives, with their files, whose part metadata is not that of the published upload. `reports` holds the answer of
    /// each drive of `stored`, in the same order.
    pub(super) fn find(stored: &StoredUpload, published: &[ObjectPartInfo], reports: &[Vec<Option<ObjectPartInfo>>]) -> Vec<Self> {
        let part_dir = path_join(&[&stored.upload_id_path, &stored.file_info.data_dir]);
        let drives = stored.online_disks.iter().zip(reports);
        drives.filter_map(|(disk, report)| {
            let paths: Vec<String> = published
                .iter()
                .enumerate()
                .filter(|(index, part)| !report.get(*index).and_then(Option::as_ref).is_some_and(|held| same_upload(held, part)))
                .map(|(_, part)| path_join(&[&part_dir, &format!("part.{}", part.number)]))
                .collect();
            disk.clone().filter(|_| !paths.is_empty()).map(|disk| Self { disk, paths })
        })
        .collect()
    }

    /// Removes the files, so that the healing of the object writes them anew. A drive that cannot remove them takes no part
    /// in the rename.
    pub(super) async fn discard(&self, volume: &str, disks: &mut DiskList) {
        if self.disk.delete_bulk(&GLOBAL_CONTEXT, volume.to_string(), self.paths.clone()).await.is_err() {
            for slot in disks.iter_mut().filter(|slot| slot.as_ref().is_some_and(|disk| Arc::ptr_eq(disk, &self.disk))) {
                *slot = None;
            }
        }
    }
}
