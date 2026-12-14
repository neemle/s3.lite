
#![warn(unused_must_use)]

pub mod complete_upload;

mod read_part;
mod constants;
mod erasure_objects_erasure_multipart2;
mod erasure_objects_erasure_multipart3;
mod stale_upload_cleaner;
mod multipart_list_entry;
mod uploads_pagination;
mod disk_list;
mod part_rename;
mod erasure_objects_erasure_multipart4;
mod upload_page;
mod upload_metadata;
mod erasure_objects_erasure_multipart4_erasure_objects_erasure_multipart4;
mod erasure_objects_erasure_multipart5;
mod part_write;
mod erasure_objects_erasure_multipart6;
mod erasure_objects_erasure_multipart7;
mod parts_listing;
mod parts_quorum;
mod erasure_objects_erasure_multipart8;

#[cfg(test)]
mod metadata_unit_tests;
#[cfg(test)]
pub(crate) mod memory_drive_tests;
#[cfg(test)]
pub(crate) mod upload_lifecycle_tests;
#[cfg(test)]
mod completion_flow_tests;
#[cfg(test)]
mod upload_drive_policy_tests;
#[cfg(test)]
mod stale_upload_cleaner_tests;
#[cfg(test)]
mod stray_part_tests;
#[cfg(test)]
mod rolling_restart_tests;
#[cfg(test)]
mod upload_id_segment_tests;

pub use read_part::{
    extract_mod_time_from_upload_id_dir, multipart_upload_info, obj_part_to_part_err,
    part_info_of, read_parts, time_since,
};
pub use constants::{MULTIPART_METADATA_SCAN_CONCURRENCY, MULTIPART_META_BUCKET, MULTIPART_META_OBJECT};
pub use erasure_objects_erasure_multipart2::ErasureObjectsErasureMultipart2;
pub use erasure_objects_erasure_multipart3::ErasureObjectsErasureMultipart3;
pub use stale_upload_cleaner::StaleUploadCleaner;
pub use multipart_list_entry::MultipartListEntry;
pub use uploads_pagination::UploadsPagination;
pub use part_rename::PartRename;
pub use erasure_objects_erasure_multipart4::ErasureObjectsErasureMultipart4;
pub use erasure_objects_erasure_multipart5::ErasureObjectsErasureMultipart5;
pub use part_write::PartWrite;
pub use erasure_objects_erasure_multipart6::ErasureObjectsErasureMultipart6;
pub use erasure_objects_erasure_multipart7::ErasureObjectsErasureMultipart7;
pub use parts_listing::PartsListing;
pub use parts_quorum::PartsQuorum;
pub use erasure_objects_erasure_multipart8::ErasureObjectsErasureMultipart8;
pub use crate::erasure_multipart::complete_upload::ErasureObjectsErasureMultipart1;
pub use s3lite_types::reloc::erasure::multipart_marker_time;
pub use s3lite_types::reloc::erasure::multipart_upload_time;

