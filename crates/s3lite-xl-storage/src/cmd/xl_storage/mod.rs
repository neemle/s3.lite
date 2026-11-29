//! PORT OF go-src/cmd/xl-storage.go (3386 lines)

#![warn(unused_must_use)]

#[cfg(test)]
mod tests;

#[cfg(test)]
mod rename_metadata_tests;

mod constants;
mod format_xl;
mod err_error;
mod error_glob;
mod xl_storage_format_state;
mod xl_storage;
mod xl_storage_check_make;
mod xl_storage_delete_list;
mod xl_storage_move;
mod xl_storage_write_read;
mod xl_storage_read;
mod xl_storage_read_check;
mod xl_storage_open;
mod xl_storage_write;
mod xl_storage_delete;
mod xl_storage_rename_parse;
mod xl_storage_commit_stage;
mod xl_storage_rename_verify;
mod xl_storage_clean;
mod delete_version_req;
mod volume_path;
mod meta_target;
mod volume_file;
mod byte_range;
mod sync_file_source;
mod direct_write;
mod write_spec;
mod part_check;
mod rename_state;
mod bitrot_spec;
mod send_ptr;

pub use constants::{ALIGNED_BUF, BIG_FILE_THRESHOLD};
pub(crate) use constants::{ALMOST_FILLED_PERCENT, XL_STORAGE_FORMAT_FILE_BACKUP};
pub(crate) use format_xl::{check_path_length, is_valid_volname};
pub use format_xl::new_xl_storage;
pub use err_error::list_vols;
pub(crate) use error_glob::map_os_error;
pub use error_glob::convert_access_error;
pub use xl_storage_format_state::XlStorageFormatState;
pub use xl_storage::XlStorage;
pub(crate) use delete_version_req::DeleteVersionReq;
pub(crate) use volume_path::VolumePath;
pub(crate) use meta_target::MetaTarget;
pub(crate) use volume_file::VolumeFile;
pub(crate) use byte_range::ByteRange;
pub(crate) use sync_file_source::SyncFileSource;
pub(crate) use direct_write::DirectWrite;
pub(crate) use write_spec::WriteSpec;
pub(crate) use part_check::PartCheck;
pub(crate) use bitrot_spec::BitrotSpec;
pub(crate) use send_ptr::SendPtr;
pub use s3lite_types::reloc::xl_consts::ReadOptions;
pub use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
pub use s3lite_types::reloc::xl_consts::XL_STORAGE_FORMAT_FILE;

