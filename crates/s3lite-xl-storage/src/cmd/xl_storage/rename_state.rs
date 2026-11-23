use crate::domain::kernel::pathx;
use s3lite_ports::ports::storage::RenameMove;

/// RenameState is what the stages of RenameData share: the resolved paths, the destination's current xl.meta and
/// the legacy (xl.json era) data that has to survive the rename.
pub(super) struct RenameState<'a> {
    pub(super) mv: &'a RenameMove,
    pub(super) src_volume_dir: String,
    pub(super) dst_volume_dir: String,
    pub(super) src_file_path: String,
    pub(super) dst_file_path: String,
    pub(super) src_data_path: String,
    pub(super) dst_data_path: String,
    // directory of the destination object
    pub(super) dst_object_dir: String,
    // current xl.meta of the destination, empty when there is none
    pub(super) dst_buf: Vec<u8>,
    pub(super) skip_parent: String,
    pub(super) legacy_data_path: String,
    pub(super) legacy_entries: Vec<String>,
    pub(super) legacy_preserved: bool,
    // indicates if RenameData() is called by healing.
    pub(super) healing: bool,
    // renameAll only for objects that have xl.meta not saved inline.
    pub(super) data_not_inline: bool,
    // data dir of the replaced version that the caller purges, empty if none
    pub(super) old_data_dir: String,
}

impl RenameState<'_> {
/// setDstBuf records the destination's current xl.meta together with the parent directory below which no
    /// directories have to be created.
    pub(super) fn set_dst_buf(&mut self, dst_buf: Vec<u8>) {
        // Set skipParent to skip mkdirAll() calls for deeply nested objects
        // - if its an overwrite
        // - if its a versioned object
        //
        // This can potentiall reduce syscalls by strings.Split(path, "/")
        // times relative to the object name.
        self.skip_parent = if dst_buf.is_empty() { self.dst_volume_dir.clone() } else { pathx::dir(&self.dst_file_path) };
        self.dst_buf = dst_buf;
    }
}
