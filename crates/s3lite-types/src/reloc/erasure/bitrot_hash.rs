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

/// BitrotHash is the streaming checksum of one bitrot algorithm. `Sum` leaves the running state untouched; the
/// block size is only needed by the bitrot self test.
pub struct BitrotHash {
    pub(super) digest: Box<dyn DynDigest + Send>,
    pub(super) block_size: usize,
}

impl BitrotHash {
pub(super) fn new(digest: Box<dyn DynDigest + Send>, block_size: usize) -> Self {
        BitrotHash { digest, block_size }
    }

/// Write adds more data to the running hash. It never fails.
    pub fn write_from(&mut self, buffer: &[u8]) -> Result<usize> {
        self.digest.update(buffer);
        Ok(buffer.len())
    }

/// Sum appends the current hash to b and returns the resulting slice.
    pub fn sum(&self, bytes: &[u8]) -> Vec<u8> {
        let mut out = bytes.to_vec();
        out.extend_from_slice(&self.digest.box_clone().finalize());
        out
    }

pub fn reset(&mut self) {
        self.digest.reset();
    }

pub fn size(&self) -> usize {
        self.digest.output_size()
    }

pub fn block_size(&self) -> usize {
        self.block_size
    }
}

// The hash absorbs everything written to it (`std::io::copy(&mut src, &mut hash)`).
impl std::io::Write for BitrotHash {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        BitrotHash::write_from(self, buffer).map_err(std::io::Error::other)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
