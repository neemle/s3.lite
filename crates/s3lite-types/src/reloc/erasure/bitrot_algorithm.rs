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
use crate::reloc::erasure::constants::{BITROT_ALGORITHMS, BLAKE2B512, HIGHWAY_HASH256, HIGHWAY_HASH256_S, SHA256};
use crate::reloc::erasure::bitrot_verify::unsupported_bitrot_algorithm;
use crate::reloc::erasure::highway_bitrot::HighwayBitrot;
use crate::reloc::erasure::bitrot_hash::BitrotHash;

impl BitrotAlgorithm {
// New returns a new hash.Hash calculating the given bitrot algorithm.
    pub fn new(&self) -> BitrotHash {
        match *self {
            SHA256 => BitrotHash::new(Box::new(sha2::Sha256::default()), 64),
            BLAKE2B512 => BitrotHash::new(Box::new(blake2::Blake2b512::default()), 128),
            HIGHWAY_HASH256 | HIGHWAY_HASH256_S => BitrotHash::new(Box::new(HighwayBitrot::new()), 32),
            _ => unsupported_bitrot_algorithm(),
        }
    }

// Available reports whether the given algorithm is available.
    pub(crate) fn available(&self) -> bool {
        BITROT_ALGORITHMS.contains_key(self)
    }

// String returns the string identifier for a given bitrot algorithm.
    // If the algorithm is not supported String panics.
    pub fn string(&self) -> String {
        match BITROT_ALGORITHMS.get(self) {
            Some(name) => name.to_string(),
            None => unsupported_bitrot_algorithm(),
        }
    }
}

impl std::fmt::Display for BitrotAlgorithm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}

/// BitrotAlgorithm specifies a algorithm used for bitrot protection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BitrotAlgorithm(pub u32);

impl BitrotAlgorithm {

}
