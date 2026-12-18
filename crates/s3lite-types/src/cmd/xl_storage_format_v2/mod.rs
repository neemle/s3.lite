
#![warn(unused_must_use)]

pub(crate) mod constants;
pub(crate) mod sys_meta;
mod bytes_version;
mod merge_versions;
pub(crate) mod version_type;
pub(crate) mod erasure_algo;
mod checksum_algo;
pub(crate) mod xl_meta_v2_delete_marker;
mod xl_meta_v2_object;
pub(crate) mod xl_meta_v2_version;
pub(crate) mod xl_flags;
pub(crate) mod xl_meta_v2_version_header;
mod no_data_reader;
mod xl_meta_v2_shallow_version;
pub(crate) mod xl_meta_v2;
mod xl_meta_v2_append;
mod xl_meta_v2_delete_find;
mod xl_meta_v2_record_delete;
mod xl_meta_v2_add_shared;
mod delete_version_ctx;
mod xl_meta_data_dir_decoder;
mod xl_meta_data_dir_decoder_object_v2;
pub(crate) mod file_info_request;
mod version_scan;
mod merge_state;
mod null_recount;
mod latest_vote;
mod header_votes;
pub(crate) mod xl_meta_buf;
mod buf_scan;

pub(crate) use constants::{INVALID_ERASURE_ALGO, LAST_ERASURE_ALGO, XL_HEADER_VERSION};
pub use constants::{
    DELETE_TYPE, HIGHWAY_HASH, LEGACY_TYPE, META_DATA_READ_DEFAULT, META_TIER_NAME,
    META_TIER_OBJ_NAME, META_TIER_STATUS, META_TIER_VERSION_ID, OBJECT_TYPE, REED_SOLOMON,
    XL_FLAG_FREE_VERSION, XL_FLAG_INLINE_DATA, XL_FLAG_USES_DATA_DIR, XL_META_VERSION,
    XL_VERSION_CURRENT,
};
pub(crate) use sys_meta::{rfc3339_nano, sys_has, sys_key};
pub use sys_meta::{
    check_xl2_v1, decode_xl_headers, is_indexed_meta_v2, is_xl2_v1_format, meta_data_pool_get,
    meta_data_pool_put, read_xl_meta_no_data,
};
pub use bytes_version::{
    delete_state_entries, delete_target_bytes, needs_version_update, purge_not_complete,
    requested_version_bytes,
};
pub use merge_versions::merge_xlv2_versions;
mod version_revision;
pub use version_revision::{RevisionKey, version_revision};
pub use xl_meta_v2_add_shared::body_data_dir;
pub(crate) use merge_versions::count_xlv2_versions;
#[cfg(test)]
pub(crate) use merge_versions::single_null_version_streams;
pub use version_type::VersionType;
pub use erasure_algo::ErasureAlgo;
pub use checksum_algo::ChecksumAlgo;
pub use xl_meta_v2_delete_marker::XlMetaV2DeleteMarker;
pub use xl_meta_v2_object::XlMetaV2Object;
pub use xl_meta_v2_version::XlMetaV2Version;
pub use xl_flags::XlFlags;
pub use xl_meta_v2_version_header::XlMetaV2VersionHeader;
pub use xl_meta_v2_shallow_version::XlMetaV2ShallowVersion;
pub use xl_meta_v2::XlMetaV2;
pub(crate) use xl_meta_data_dir_decoder::XlMetaDataDirDecoder;
pub(crate) use xl_meta_data_dir_decoder_object_v2::XlMetaDataDirDecoderObjectV2;
pub use file_info_request::FileInfoRequest;
pub use xl_meta_buf::XlMetaBuf;
pub use s3lite_msgp as msgp;

