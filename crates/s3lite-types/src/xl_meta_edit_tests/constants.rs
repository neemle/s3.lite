use crate::internal::http as xhttp;
use crate::cmd::VERSION_PURGE_STATUS_KEY;
use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::storage_errors::StorageError;
use crate::cmd::xl_storage_format_v1::{ErasureInfo, ObjectPartInfo, StatInfo, XlMetaV1Object};
use crate::cmd::xl_storage_format_v2::{
    FileInfoRequest, LEGACY_TYPE, META_TIER_NAME, META_TIER_STATUS, OBJECT_TYPE, VersionType,
    XlMetaV2, XlMetaV2Version,
};
use crate::internal::bucket::replication;
use crate::reloc::erasure::{X_SRV_DATA_MOV, X_SRV_HEALING};
use crate::domain::types::RequestError;
use crate::xl_meta_fixtures_tests::{
    FIRST_DIR, FIRST_VERSION, FREE_VERSION_ID, MARKER_VERSION, SECOND_DIR, SECOND_VERSION, ids,
    key, legacy_layout, legacy_object, marker, meta_of, object, request, stored_version,
    transitioned, version_bytes, with_free_version,
};
use s3lite_time::Timestamp;
use std::collections::HashMap;

pub(super) const SECOND: i64 = 1_000_000_000;
