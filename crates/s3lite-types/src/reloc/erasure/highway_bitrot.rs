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
use crate::reloc::erasure::constants::MAGIC_HIGHWAY_HASH256_KEY;

/// HighwayHash-256 keyed with `magicHighwayHash256Key`; the sum is the four little endian u64 words
/// (the on-disk bitrot contract, pinned by `bitrotSelfTest`).
#[derive(Clone)]
pub(crate) struct HighwayBitrot {
    pub(super) hasher: highway::HighwayHasher,
}

impl HighwayBitrot {
pub fn new() -> Self {
        let mut words = [0u64; 4];
        for (w, chunk) in words.iter_mut().zip(MAGIC_HIGHWAY_HASH256_KEY.chunks_exact(8)) {
            *w = u64::from_le_bytes(chunk.try_into().unwrap());
        }
        HighwayBitrot { hasher: highway::HighwayHasher::new(highway::Key(words)) }
    }
}

impl DynDigest for HighwayBitrot {
    fn update(&mut self, data: &[u8]) {
        highway::HighwayHash::append(&mut self.hasher, data);
    }
    fn finalize_into(self, buffer: &mut [u8]) -> std::result::Result<(), digest::InvalidBufferSize> {
        let mut me = self;
        me.finalize_into_reset(buffer)
    }
    fn finalize_into_reset(&mut self, out: &mut [u8]) -> std::result::Result<(), digest::InvalidBufferSize> {
        if out.len() != 32 {
            return Err(digest::InvalidBufferSize);
        }
        for (chunk, w) in out.chunks_exact_mut(8).zip(highway::HighwayHash::finalize256(self.hasher.clone())) {
            chunk.copy_from_slice(&w.to_le_bytes());
        }
        *self = HighwayBitrot::new();
        Ok(())
    }
    fn reset(&mut self) {
        *self = HighwayBitrot::new();
    }
    fn output_size(&self) -> usize {
        32
    }
    fn box_clone(&self) -> Box<dyn DynDigest> {
        Box::new(self.clone())
    }
}
