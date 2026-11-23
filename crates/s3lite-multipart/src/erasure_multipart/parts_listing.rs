use crate::prelude::*;
use crate::*;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::erasure_multipart::read_part::read_parts;

/// The parts of one upload as the drives hold them.
pub struct PartsListing<'a> {
    pub(super) set: &'a ErasureObjects,
    pub(super) upload: UploadRef<'a>,
    pub(super) online_disks: Vec<Option<Arc<dyn StorageAPI>>>,
    pub(super) read_quorum: isize,
    pub(super) part_dir: String,
}

impl<'a> PartsListing<'a> {
pub(super) fn new(set: &'a ErasureObjects, upload: UploadRef<'a>, file_info: &FileInfo) -> Self {
        let upload_id_path = set.get_upload_id_dir(upload.bucket, upload.object, upload.upload_id);
        Self {
            set,
            upload,
            online_disks: set.get_disks(),
            read_quorum: file_info.read_quorum(set.default_r_quorum() as isize),
            part_dir: path_join(&[&upload_id_path, &file_info.data_dir]) + SLASH_SEPARATOR,
        }
    }

/// The numbers of the parts that follow the marker, in quorum; empty when there is nothing to list.
    pub(super) async fn part_numbers_after(&self, part_number_marker: i32) -> Result<Vec<i32>> {
        let part_numbers = match self.set.list_parts(&self.online_disks, &self.part_dir, self.read_quorum).await {
            Ok(part_numbers) => part_numbers,
            // This means that fi.DataDir, is not yet populated so we return an empty response.
            Err(error) if s3lite_errkit::has(&error, &StorageError::FileNotFound) => return Ok(Vec::new()),
            Err(error) => return Err(to_object_err(error, &[self.upload.bucket, self.upload.object, self.upload.upload_id])),
        };
        if part_number_marker <= 0 {
            return Ok(part_numbers);
        }

        let wide_numbers: Vec<i64> = part_numbers.iter().map(|&number| i64::from(number)).collect();
        let marker_index = object_part_index_nums(&wide_numbers, i64::from(part_number_marker));
        // A marker that is not present among what is present on the server, or that is at the end of the list, leaves nothing to list.
        if marker_index == -1 || (marker_index + 1) as usize >= part_numbers.len() {
            return Ok(Vec::new());
        }
        Ok(part_numbers[(marker_index + 1) as usize..].to_vec())
    }

pub(super) async fn read(&self, part_numbers: &[i32]) -> Result<Vec<ObjectPartInfo>> {
        let part_meta_paths: Vec<String> = part_numbers.iter().map(|number| path_join(&[&self.part_dir, &format!("part.{number}.meta")])).collect();
        read_parts(&self.online_disks, self.set.sys().multipart(), &part_meta_paths, part_numbers, self.read_quorum)
            .await
            .map_err(|error| to_object_err(error, &[self.upload.bucket, self.upload.object, self.upload.upload_id]))
    }
}
