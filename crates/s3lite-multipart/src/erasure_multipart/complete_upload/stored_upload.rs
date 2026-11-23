use crate::*;
use crate::erasure_multipart::complete_upload::disk_list::DiskList;

/// The metadata of an upload as the drives hold it.
pub struct StoredUpload {
    pub(super) file_info: FileInfo,
    pub(super) parts_metadata: Vec<FileInfo>,
    pub(super) online_disks: DiskList,
    pub(super) upload_id_path: String,
    pub(super) write_quorum: isize,
    pub(super) read_quorum: isize,
}
