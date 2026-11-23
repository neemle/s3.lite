//! PORT OF go-src/cmd/storage-datatypes.go (564 lines)

#![warn(unused_must_use)]

mod delete_options;
mod base_options;
mod rename_options;
mod disk_info_options;
mod disk_info;
mod disk_metrics;
mod zero_u32;
mod vols_info;
mod vol_info;
mod files_info;
mod file_info_versions;
mod raw_file_info;
mod file_info;
mod delete_version_handler_params;
mod metadata_handler_params;
mod update_metadata_opts;
mod check_parts_handler_params;
mod delete_file_handler_params;
mod rename_data_handler_params;
mod rename_data_inline_handler_params;
mod rename_file_handler_params;
mod rename_part_handler_params;
mod read_all_handler_params;
mod write_all_handler_params;
mod rename_data_resp;
mod constants;
mod check_parts_resp;
mod local_disk_i_ds;
mod list_dir_result;
mod read_parts_req;
mod read_parts_resp;
mod delete_bulk_req;
mod delete_versions_errs_resp;

pub use delete_options::DeleteOptions;
pub use base_options::BaseOptions;
pub use rename_options::RenameOptions;
pub use disk_info_options::DiskInfoOptions;
pub use disk_info::DiskInfo;
pub use disk_metrics::DiskMetrics;
pub use zero_u32::{new_file_info, new_rename_data_inline_handler_params};
pub use vols_info::VolsInfo;
pub use vol_info::VolInfo;
pub use files_info::FilesInfo;
pub use file_info_versions::FileInfoVersions;
pub use raw_file_info::RawFileInfo;
pub use file_info::FileInfo;
pub use delete_version_handler_params::DeleteVersionHandlerParams;
pub use metadata_handler_params::MetadataHandlerParams;
pub use update_metadata_opts::UpdateMetadataOpts;
pub use check_parts_handler_params::CheckPartsHandlerParams;
pub use delete_file_handler_params::DeleteFileHandlerParams;
pub use rename_data_handler_params::RenameDataHandlerParams;
pub use rename_data_inline_handler_params::RenameDataInlineHandlerParams;
pub use rename_file_handler_params::RenameFileHandlerParams;
pub use rename_part_handler_params::RenamePartHandlerParams;
pub use read_all_handler_params::ReadAllHandlerParams;
pub use write_all_handler_params::WriteAllHandlerParams;
pub use rename_data_resp::RenameDataResp;
pub use constants::{
    CHECK_PART_DISK_NOT_FOUND, CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_NOT_FOUND,
    CHECK_PART_SUCCESS, CHECK_PART_UNKNOWN, CHECK_PART_VOLUME_NOT_FOUND,
};
pub use check_parts_resp::CheckPartsResp;
pub use local_disk_i_ds::LocalDiskIDs;
pub use list_dir_result::ListDirResult;
pub use read_parts_req::ReadPartsReq;
pub use read_parts_resp::ReadPartsResp;
pub use delete_bulk_req::DeleteBulkReq;
pub use delete_versions_errs_resp::DeleteVersionsErrsResp;
pub use crate::reloc::erasure::VERSION_PURGE_STATUS_KEY;

use zero_u32::{is_zero_u32};
