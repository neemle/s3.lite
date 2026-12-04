//! PORT OF go-src/cmd/erasure-object.go (2823 lines)

#![warn(unused_must_use)]

mod object_info_get_fn;
mod info_version;
mod delete_version;
mod hash_reader_src;
mod metadata_stamp;
mod source_metadata;
mod metadata_copy;
mod read_lock_hold;
mod object_read_session;
mod erasure_objects;
mod erasure_objects_put;
mod erasure_objects_metadata;
mod read_window;
#[cfg(test)]
mod object_window_tests;
mod object_snapshot;
mod object_decoder;
#[cfg(test)]
mod object_decoder_tests;
mod dangling_evidence;
mod disk_slots;
mod disk_responses;
mod object_quorum;
#[cfg(test)]
mod object_quorum_tests;
#[cfg(test)]
pub(crate) mod local_drive_tests;
mod quorum_outcome;
mod file_info_lookup;
mod disk_renames;
mod inline_encoding;
mod pooled_buffer;
mod metacache_write;
#[cfg(test)]
mod metacache_encode_tests;
mod disk_set;
mod inline_buffers;
mod lock_handle;
mod drive_layout;
mod staged_object;
mod shard_writers;
mod put_object;
mod put_object_fill_commit;
mod disks;
mod version_deletion;
mod bulk_deletion;
mod expiry_rules;
mod delete_target;
mod delete_mode;
mod object_deletion;
#[cfg(test)]
mod object_deletion_tests;
#[cfg(test)]
mod delete_arms_tests;
#[cfg(test)]
mod hash_reader_src_tests;
#[cfg(test)]
pub(crate) mod info_version_dangling_audit_tests;
#[cfg(test)]
mod info_version_reads_tests;
#[cfg(test)]
mod metadata_stamp_tests;
#[cfg(test)]
mod put_object_staging_tests;
#[cfg(test)]
mod put_finalize_tests;
#[cfg(test)]
mod version_deletion_tests;
#[cfg(test)]
mod disk_renames_tests;
#[cfg(test)]
mod dangling_evidence_tests;
#[cfg(test)]
mod dangling_purge_tests;
mod object_deletion_delete;
mod transition;

pub use object_info_get_fn::ObjectInfoGetFn;
pub use info_version::{
    all_drives_answered, audit_dangling_object_deletion, count_online_disks, delete_marker_error,
    er_get_object_info_fn, file_info_from_raw, g14_ignored_targets, has_version,
    holds_inline_data, join_errs, listing_read_quorum_error, missing_version_error,
    pick_latest_quorum_files_info, read_all_raw_file_info, read_all_xl, should_check_for_dangling,
};
pub use delete_version::rename_data;
pub use hash_reader_src::HashReaderSrc;
pub use read_window::ReadWindow;
pub use object_snapshot::ObjectSnapshot;
pub use dangling_evidence::DanglingEvidence;

