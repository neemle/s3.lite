use base64::Engine as _;
use s3lite_kernel::internal::ioutil as xioutil;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as RawURLEncoding;
use s3lite_msgp as msgp;
use s3lite_admin_types as admin_types;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use digest::DynDigest;
use tokio::io::{AsyncRead, AsyncReadExt};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_logger::internal::logger;
use crate::reloc::replication::{
    REPLICATION_RESET, REPLICATION_STATUS, REPLICATION_TIMESTAMP, REPLICA_STATUS,
    REPLICA_TIMESTAMP, ReplicationState, equals, replication_statuses_map,
    version_purge_statuses_map,
};
use crate::reloc::reserved::{RESERVED_METADATA_PREFIX, RESERVED_METADATA_PREFIX_LOWER};
use crate::cmd::storage_datatypes::{
    CHECK_PART_DISK_NOT_FOUND, CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_NOT_FOUND,
    CHECK_PART_SUCCESS, CHECK_PART_UNKNOWN, CHECK_PART_VOLUME_NOT_FOUND,
};
use crate::cmd::storage_errors::StorageError;
use s3lite_kernel::domain::kernel::miscutil::{ceil_frac, unwrap_all};
use const_format::concatcp;
use s3lite_bucket_rules::internal::bucket::replication;
use s3lite_kernel::domain::kernel::amztime;
use chrono::{TimeZone, Utc};
use std::sync::{Arc, LazyLock};
use crate::reloc::msgp_read::{read_field, read_map_fields};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::reloc::erasure::bitrot_algorithm::BitrotAlgorithm;

pub(crate) const TIER_FVID: &str = "tier-free-versionID";

pub(crate) const TIER_FV_MARKER: &str = "tier-free-marker";

pub(crate) const TIER_SKIP_FVID: &str = "tier-skip-fvid";

pub(crate) const ERASURE_ALGORITHM: &str = "rs-vandermonde";

pub static TIME_SENTINEL1970: LazyLock<Timestamp> = LazyLock::new(|| Timestamp::from_unix(0, 1).unwrap_or_default());

pub static X_SRV_HEALING: LazyLock<String> = LazyLock::new(|| format!("{}{}", RESERVED_METADATA_PREFIX, "healing"));

pub static X_SRV_DATA_MOV: LazyLock<String> = LazyLock::new(|| format!("{}{}", RESERVED_METADATA_PREFIX, "data-mov"));

// VersionPurgeStatusKey denotes purge status in metadata
pub const VERSION_PURGE_STATUS_KEY: &str = concatcp!(RESERVED_METADATA_PREFIX_LOWER, "purgestatus");

// magic HH-256 key as HH-256 hash of the first 100 decimals of π as utf-8 string with a zero key.
pub static MAGIC_HIGHWAY_HASH256_KEY: &[u8] = b"\x4b\xe7\x34\xfa\x8e\x23\x8a\xcd\x26\x3e\x83\xe6\xbb\x96\x85\x52\x04\x0f\x93\x5d\xa3\x9f\x44\x14\x97\xe0\x9d\x13\x22\xde\x36\xa0";

pub(crate) static BITROT_ALGORITHMS: LazyLock<HashMap<BitrotAlgorithm, &'static str>> = LazyLock::new(|| {
    let mut map = HashMap::new();
    map.insert(SHA256, "sha256");
    map.insert(BLAKE2B512, "blake2b");
    map.insert(HIGHWAY_HASH256, "highwayhash256");
    map.insert(HIGHWAY_HASH256_S, "highwayhash256S");
    map
});

// SHA256 represents the SHA-256 hash function
pub const SHA256: BitrotAlgorithm = BitrotAlgorithm(1 + 0);

// HighwayHash256 represents the HighwayHash-256 hash function
pub const HIGHWAY_HASH256: BitrotAlgorithm = BitrotAlgorithm(1 + 1);

// HighwayHash256S represents the Streaming HighwayHash-256 hash function
pub const HIGHWAY_HASH256_S: BitrotAlgorithm = BitrotAlgorithm(1 + 2);

// BLAKE2b512 represents the BLAKE2b-512 hash function
pub const BLAKE2B512: BitrotAlgorithm = BitrotAlgorithm(1 + 3);

// DefaultBitrotAlgorithm is the default algorithm used for bitrot protection.
pub const DEFAULT_BITROT_ALGORITHM: BitrotAlgorithm = HIGHWAY_HASH256_S;
