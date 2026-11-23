use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::storage_errors::StorageError;
use crate::cmd::xl_storage_format_utils::{
    FileInfoOpts, corrupt_guard, get_all_file_info_versions, get_file_info,
    get_file_info_versions, hash_deterministic_bytes, hash_deterministic_string,
};
use crate::cmd::xl_storage_format_v2::{
    DELETE_TYPE, META_DATA_READ_DEFAULT, XL_FLAG_FREE_VERSION, XL_HEADER_VERSION, XL_META_VERSION,
    XlMetaBuf, XlMetaV2, XlMetaV2VersionHeader, is_indexed_meta_v2, read_xl_meta_no_data,
};
use crate::cmd::xl_storage_meta_inline::XlMetaInlineData;
use crate::reloc::erasure::TIME_SENTINEL1970;
use crate::xl_meta_fixtures_tests::{
    FIRST_DIR, FIRST_VERSION, FREE_VERSION_ID, Faulty, MARKER_VERSION, SECOND_DIR, SECOND_VERSION,
    encoded, indexed, legacy_layout, legacy_payload, marker, meta_of, object, stored_version,
    version_bytes, with_free_version,
};
use s3lite_time::Timestamp;

pub(super) const SECOND: i64 = 1_000_000_000;
