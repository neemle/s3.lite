use s3lite_msgp as msgp;
use crate::internal::http as xhttp;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::cmd::xl_storage_format_v1::{ObjectPartInfo, XlMetaV1Object, is_xl_meta_erasure_info_valid};
use crate::prelude::Result;
use s3lite_kernel::domain::kernel::metaprefix::{
    MetaPrefix, has_internal_prefix, has_internal_prefix_longer, to_logical,
};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;
use indexmap::IndexMap;
use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::storage_errors::StorageError;
use crate::cmd::xl_storage_format_utils::{corrupt_guard, hash_deterministic_bytes, hash_deterministic_string};
use crate::reloc::ilm::{
    TRANSITIONED_OBJECT_NAME, TRANSITIONED_VERSION_ID, TRANSITION_STATUS, TRANSITION_TIER,
    is_restored_object_on_disk,
};
use crate::reloc::misc::get_internal_replication_state;
use crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use std::collections::HashMap;
use crate::internal::bucket::{lifecycle, replication};
use crate::cmd::xl_storage_meta_inline::XlMetaInlineData;
use crate::cmd::xl_storage_meta_prefix::XlMetaSettings;
use crate::reloc::erasure::{
    TIER_FVID, TIER_FV_MARKER, VERSION_PURGE_STATUS_KEY, X_SRV_DATA_MOV, X_SRV_HEALING,
    parse_internal_replication_state,
};
use crate::reloc::replication::{REPLICATION_STATUS, REPLICATION_TIMESTAMP, REPLICA_STATUS, REPLICA_TIMESTAMP, equals};
use crate::internal::bpool;
use crate::internal::config::storageclass;
use crate::cmd::subsys_log::storage_log_if;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::reloc::xl_consts::NULL_VERSION_ID;
use crate::cmd::xl_storage_delete_marker::delete_marker_metadata;
use crate::domain::types::typed_errors::RequestError;
use crate::cmd::xl_storage_format_v2::version_type::VersionType;
use crate::cmd::xl_storage_format_v2::erasure_algo::ErasureAlgo;
use crate::cmd::xl_storage_format_v2::checksum_algo::ChecksumAlgo;
use crate::cmd::xl_storage_format_v2::xl_flags::XlFlags;

// XL header specifies the format
pub(crate) static XL_HEADER: [u8; 4] = [b'X', b'L', b'2', b' '];

// Current version being written.
pub static XL_VERSION_CURRENT: LazyLock<[u8; 4]> = LazyLock::new(|| {
    // func init() { binary.LittleEndian.PutUint16(xlVersionCurrent[0:2], xlVersionMajor) ... }
    let mut buffer = [0u8; 4];
    buffer[0..2].copy_from_slice(&XL_VERSION_MAJOR.to_le_bytes());
    buffer[2..4].copy_from_slice(&XL_VERSION_MINOR.to_le_bytes());
    buffer
});

//msgp:clearomitted

//go:generate msgp -file=$GOFILE -unexported
//go:generate stringer -type VersionType,ErasureAlgo -output=xl-storage-format-v2_string.go $GOFILE

// Breaking changes.
// Newer versions cannot be read by older software.
// This will prevent downgrades to incompatible versions.
pub(crate) const XL_VERSION_MAJOR: u16 = 1;

// Non breaking changes.
// Bumping this is informational, but should be done
// if any change is made to the data stored, bumping this
// will allow to detect the exact version later.
pub(crate) const XL_VERSION_MINOR: u16 = 3;

// List of different types of journal type
pub(crate) const INVALID_VERSION_TYPE: VersionType = VersionType(0);

pub const OBJECT_TYPE: VersionType = VersionType(1);

pub const DELETE_TYPE: VersionType = VersionType(2);

pub const LEGACY_TYPE: VersionType = VersionType(3);

pub(crate) const LAST_VERSION_TYPE: VersionType = VersionType(4);

// List of currently supported erasure coding algorithms
pub(crate) const INVALID_ERASURE_ALGO: ErasureAlgo = ErasureAlgo(0);

pub const REED_SOLOMON: ErasureAlgo = ErasureAlgo(1);

pub(crate) const LAST_ERASURE_ALGO: ErasureAlgo = ErasureAlgo(2);

// List of currently supported checksum algorithms
pub(crate) const INVALID_CHECKSUM_ALGO: ChecksumAlgo = ChecksumAlgo(0);

pub const HIGHWAY_HASH: ChecksumAlgo = ChecksumAlgo(1);

pub(crate) const LAST_CHECKSUM_ALGO: ChecksumAlgo = ChecksumAlgo(2);

pub const XL_FLAG_FREE_VERSION: XlFlags = XlFlags(1 << 0);

pub const XL_FLAG_USES_DATA_DIR: XlFlags = XlFlags(1 << 1);

pub const XL_FLAG_INLINE_DATA: XlFlags = XlFlags(1 << 2);

/// signatureErr is a signature returned when an error occurs.
pub(crate) static SIGNATURE_ERR: [u8; 4] = [b'e', b'r', b'r', 0];

pub(crate) const XL_HEADER_VERSION: u8 = 3;

pub const XL_META_VERSION: u8 = 3;

// metaTierStatus    = ReservedMetadataPrefixLower + TransitionStatus
// metaTierObjName   = ReservedMetadataPrefixLower + TransitionedObjectName
// metaTierVersionID = ReservedMetadataPrefixLower + TransitionedVersionID
// metaTierName      = ReservedMetadataPrefixLower + TransitionTier
// TODO(port): Go constant string concatenation; `concatcp!` (const_format) would make these true consts.
pub static META_TIER_STATUS: LazyLock<String> = LazyLock::new(|| format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TRANSITION_STATUS));

pub static META_TIER_OBJ_NAME: LazyLock<String> = LazyLock::new(|| format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TRANSITIONED_OBJECT_NAME));

pub static META_TIER_VERSION_ID: LazyLock<String> = LazyLock::new(|| format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TRANSITIONED_VERSION_ID));

pub static META_TIER_NAME: LazyLock<String> = LazyLock::new(|| format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TRANSITION_TIER));

// Read at most this much on initial read.
pub const META_DATA_READ_DEFAULT: usize = 4 << 10;

// Return used metadata byte slices here.
pub(crate) static META_DATA_POOL: LazyLock<bpool::Pool<Vec<u8>>> = LazyLock::new(|| bpool::Pool {
    new: Some(Box::new(|| Vec::with_capacity(META_DATA_READ_DEFAULT))),
    items: parking_lot::Mutex::new(Vec::new()),
});

pub(crate) const EMPTY_UUID: &str = "00000000-0000-0000-0000-000000000000";
