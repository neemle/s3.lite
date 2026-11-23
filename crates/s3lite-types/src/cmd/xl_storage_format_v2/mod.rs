//! PORT OF go-src/cmd/xl-storage-format-v2.go (2389 lines)

#![warn(unused_must_use)]

mod constants;
mod sys_meta;
mod bytes_version;
mod merge_versions;
mod version_type;
mod erasure_algo;
mod checksum_algo;
mod xl_meta_v2_delete_marker;
mod xl_meta_v2_object;
mod xl_meta_v2_version;
mod xl_flags;
mod xl_meta_v2_version_header;
mod no_data_reader;
mod xl_meta_v2_shallow_version;
mod xl_meta_v2;
mod xl_meta_v2_append;
mod xl_meta_v2_delete_find;
mod xl_meta_v2_record_delete;
mod xl_meta_v2_add_shared;
mod delete_version_ctx;
mod xl_meta_data_dir_decoder;
mod xl_meta_data_dir_decoder_object_v2;
mod file_info_request;
mod version_scan;
mod merge_state;
mod null_recount;
mod latest_vote;
mod header_votes;
mod xl_meta_buf;
mod buf_scan;

pub(crate) use constants::{
    EMPTY_UUID, INVALID_CHECKSUM_ALGO, INVALID_ERASURE_ALGO, INVALID_VERSION_TYPE,
    LAST_CHECKSUM_ALGO, LAST_ERASURE_ALGO, LAST_VERSION_TYPE, META_DATA_POOL, SIGNATURE_ERR,
    XL_HEADER, XL_HEADER_VERSION, XL_VERSION_MAJOR, XL_VERSION_MINOR,
};
pub use constants::{
    DELETE_TYPE, HIGHWAY_HASH, LEGACY_TYPE, META_DATA_READ_DEFAULT, META_TIER_NAME,
    META_TIER_OBJ_NAME, META_TIER_STATUS, META_TIER_VERSION_ID, OBJECT_TYPE, REED_SOLOMON,
    XL_FLAG_FREE_VERSION, XL_FLAG_INLINE_DATA, XL_FLAG_USES_DATA_DIR, XL_META_VERSION,
    XL_VERSION_CURRENT,
};
pub(crate) use sys_meta::{decode_versions, rfc3339_nano, sys_get, sys_has};
pub use sys_meta::{
    check_xl2_v1, decode_xl_headers, is_indexed_meta_v2, is_xl2_v1_format, meta_data_pool_get,
    meta_data_pool_put, read_xl_meta_no_data,
};
pub use merge_versions::merge_xlv2_versions;
pub(crate) use merge_versions::{count_xlv2_versions, single_null_version_streams};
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

use sys_meta::{append_meta_crc, has_compressed_part_index, has_reserved_prefix_longer_equal_fold, is_free_version_bookkeeping_key, sys_string, time_unix_nano, uuid_string};
use bytes_version::{apply_metadata_update, bytes_contains, clear_small_part_indices, delete_target_bytes, fill_parts, inline_data_key, needs_version_update, new_object_version, requested_version_bytes, set_delete_marker_replication_meta, skip_verified_legacy_crc, version_id_bytes};
use no_data_reader::{NoDataReader};
use delete_version_ctx::{DeleteVersionCtx};
use version_scan::{VersionScan};
use merge_state::{MergeState};
use null_recount::{NullRecount};
use latest_vote::{LatestVote};
use header_votes::{HeaderVotes};
use buf_scan::{BufScan};
