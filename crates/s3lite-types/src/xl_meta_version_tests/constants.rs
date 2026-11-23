use crate::internal::http as xhttp;
use s3lite_msgp as msgp;
use crate::cmd::VERSION_PURGE_STATUS_KEY;
use crate::cmd::storage_errors::StorageError;
use crate::cmd::xl_storage_format_v1::{ErasureInfo, ObjectPartInfo, StatInfo, XlMetaV1Object, XlMetaV1ObjectSrv};
use crate::cmd::xl_storage_format_v2::{
    DELETE_TYPE, HIGHWAY_HASH, INVALID_CHECKSUM_ALGO, INVALID_ERASURE_ALGO, LEGACY_TYPE,
    META_TIER_NAME, META_TIER_OBJ_NAME, META_TIER_STATUS, META_TIER_VERSION_ID, OBJECT_TYPE,
    REED_SOLOMON, SIGNATURE_ERR, VersionType, XL_FLAG_INLINE_DATA, XlFlags, XlMetaV2DeleteMarker,
    XlMetaV2Object, XlMetaV2Version,
};
use crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use crate::xl_meta_fixtures_tests::{
    FIRST_DIR, FIRST_VERSION, MARKER_VERSION, SECOND_DIR, key, marker, meta_of, object,
    transitioned, version_bytes,
};
use indexmap::IndexMap;
use s3lite_time::Timestamp;
use std::collections::HashMap;

pub(super) const SECOND: i64 = 1_000_000_000;
