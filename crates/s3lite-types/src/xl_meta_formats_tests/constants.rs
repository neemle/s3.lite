use s3lite_msgp as msgp;
use crate::cmd::HIGHWAY_HASH256_S;
use crate::cmd::storage_errors::StorageError;
use crate::cmd::xl_storage_format_v1::{
    ChecksumInfo, ErasureInfo, ObjectPartInfo, XlMetaV1Object, is_xl_meta_erasure_info_valid,
    is_xl_meta_format_valid,
};
use crate::cmd::xl_storage_format_v2::{
    DELETE_TYPE, HIGHWAY_HASH, OBJECT_TYPE, REED_SOLOMON, XL_FLAG_FREE_VERSION, XL_HEADER_VERSION,
    XL_META_VERSION, XlMetaV2, XlMetaV2DeleteMarker, XlMetaV2Object, XlMetaV2Version,
    XlMetaV2VersionHeader,
};
use crate::reloc::reserved::RESERVED_METADATA_PREFIX;
use crate::xl_meta_fixtures_tests::{
    FIRST_DIR, FIRST_VERSION, MARKER_VERSION, encoded, key, object, stored_version, version_bytes,
    with_meta_version,
};
use indexmap::IndexMap;
use s3lite_time::Timestamp;

pub(super) const SECOND: i64 = 1_000_000_000;

/// A moment inside the window of the releases that wrote inconsistent compression indexes.
pub(super) const WINDOW: u64 = 1_710_000_000;
