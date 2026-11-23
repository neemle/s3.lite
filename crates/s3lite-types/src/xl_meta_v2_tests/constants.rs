use s3lite_msgp as msgp;
use crate::cmd::storage_errors::StorageError;
use crate::cmd::xl_storage_format_v1::XlMetaV1Object;
use crate::cmd::xl_storage_format_v2::{
    OBJECT_TYPE, XL_FLAG_FREE_VERSION, XL_HEADER, XL_META_VERSION, XlMetaV2, XlMetaV2Version,
    check_xl2_v1,
};
use crate::cmd::xl_storage_meta_inline::XlMetaInlineData;
use crate::xl_meta_fixtures_tests::{
    FIRST_DIR, FIRST_VERSION, MARKER_VERSION, SECOND_DIR, SECOND_VERSION, encoded, file_around,
    ids, key, legacy_layout, legacy_object, legacy_payload, marker, meta_of, object, reload,
    request, stored_version, version_bytes,
};
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_time::Timestamp;

pub(super) const SECOND: i64 = 1_000_000_000;
