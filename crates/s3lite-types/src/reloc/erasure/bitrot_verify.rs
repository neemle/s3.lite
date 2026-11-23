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
use crate::reloc::erasure::constants::{BITROT_ALGORITHMS, HIGHWAY_HASH256_S, VERSION_PURGE_STATUS_KEY};
use crate::reloc::erasure::bitrot_hash::BitrotHash;
use crate::reloc::erasure::bitrot_algorithm::BitrotAlgorithm;
use crate::reloc::erasure::bitrot_verifier::BitrotVerifier;
use crate::reloc::erasure::bitrot_stream_spec::BitrotStreamSpec;

// 1970 used for special cases when xlmeta.version == 0

// hashOrder - hashes input key to return consistent
// hashed integer slice. Returned integer order is salted
// with an input key. This results in consistent order.
// NOTE: collisions are fine, we are not looking for uniqueness
// in the slices returned.
pub(crate) fn hash_order(key: &str, cardinality: i64) -> Vec<usize> {
    if cardinality <= 0 {
        // Returns an empty int slice for cardinality < 0.
        return Vec::new();
    }

    let cardinality = cardinality as usize;
    let mut nums: Vec<usize> = vec![0; cardinality];
    let key_crc = crc32fast::hash(key.as_bytes()); // crc32.Checksum(.., crc32.IEEETable)

    let start = (key_crc % (cardinality as u32)) as usize;
    for i in 1..=cardinality {
        nums[i - 1] = 1 + ((start + i) % cardinality);
    }
    nums
}

// multipartUploadTime is shared by stored records and continuation markers.
// The time is part of the immutable upload ID, so a removed marker still
// identifies the same ordering boundary.
pub fn multipart_upload_time(upload_uuid: &str) -> Option<Timestamp> {
    if upload_uuid.len() < 38 || upload_uuid.as_bytes()[36] != b'x' {
        return None;
    }
    if uuid::Uuid::parse_str(&upload_uuid[..36]).is_err() {
        return None;
    }
    let ns = upload_uuid[37..].parse::<i64>().ok()?;
    if ns <= 0 || ns.to_string() != upload_uuid[37..] {
        return None;
    }
    Some(Timestamp(Utc.timestamp_nanos(ns)))
}

pub fn multipart_marker_time(upload_id: &str) -> Option<Timestamp> {
    let decoded = RawURLEncoding.decode(upload_id).ok()?;
    let text = String::from_utf8_lossy(&decoded).to_string();
    let (_, upload_uuid) = text.split_once('.')?;
    multipart_upload_time(upload_uuid)
}

// getInternalReplicationState fetches internal replication state from the map m
pub(crate) fn parse_internal_replication_state(map: &HashMap<String, String>) -> ReplicationState {
    let mut replication_state = ReplicationState::default();
    for (k, value) in map.iter() {
        if equals(k, &[&format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, REPLICATION_TIMESTAMP)]) {
            replication_state.replica_time_stamp = amztime::parse_replication_ts(value).unwrap_or_default();
        } else if equals(k, &[&format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, REPLICA_TIMESTAMP)]) {
            replication_state.replica_time_stamp = amztime::parse_replication_ts(value).unwrap_or_default();
        } else if equals(k, &[&format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, REPLICA_STATUS)]) {
            replication_state.replica_status = replication::StatusType(value.clone());
        } else if equals(k, &[&format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, REPLICATION_STATUS)]) {
            replication_state.replication_status_internal = value.clone();
            replication_state.targets = replication_statuses_map(value);
        } else if equals(k, &[VERSION_PURGE_STATUS_KEY]) {
            replication_state.version_purge_status_internal = value.clone();
            replication_state.purge_targets = version_purge_statuses_map(value);
        } else if k.starts_with(&format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, REPLICATION_RESET)) {
            let arn = k.strip_prefix(&format!("{}-", format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, REPLICATION_RESET))).unwrap_or(k);
            replication_state.reset_statuses_map.insert(arn.to_string(), value.clone());
        }
    }
    replication_state
}

// Only the four algorithms of BITROT_ALGORITHMS exist; any other number comes from a corrupt xl.meta or a bug and fails
// the task like `logger.CriticalIf` (the error is logged, then ErrCritical is raised).
pub(super) fn unsupported_bitrot_algorithm() -> ! {
    logger::log_if(&GLOBAL_CONTEXT, "", anyhow!("Unsupported bitrot algorithm"), &[]);
    std::panic::panic_any(logger::ERR_CRITICAL)
}

// NewBitrotVerifier returns a new BitrotVerifier implementing the given algorithm.
pub fn new_bitrot_verifier(algorithm: BitrotAlgorithm, checksum: Vec<u8>) -> BitrotVerifier {
    BitrotVerifier { algorithm: algorithm, sum: checksum }
}

// BitrotAlgorithmFromString returns a bitrot algorithm from the given string representation.
// It returns 0 if the string representation does not match any supported algorithm.
// The zero value of a bitrot algorithm is never supported.
pub fn bitrot_algorithm_from_string(text: &str) -> BitrotAlgorithm {
    let bitrot_algorithm = BitrotAlgorithm::default();
    for (alg, name) in BITROT_ALGORITHMS.iter() {
        if *name == text {
            return *alg;
        }
    }
    bitrot_algorithm
}

// ---- bitrot verification (moved from cmd::bitrot: the local drive's VerifyFile / CheckParts call it) ----

// Returns the size of the file with bitrot protection
pub fn bitrot_shard_file_size(size: i64, shard_size: i64, algo: BitrotAlgorithm) -> i64 {
    if algo != HIGHWAY_HASH256_S {
        return size;
    }
    ceil_frac(size, shard_size) * (algo.new().size() as i64) + size
}

// hashStream feeds everything `r` yields into `h`: the number of bytes read.
async fn hash_stream(hash: &mut BitrotHash, reader: &mut (dyn AsyncRead + Unpin + Send), buffer: &mut [u8]) -> std::io::Result<i64> {
    let mut total: i64 = 0;
    loop {
        match reader.read(buffer).await? {
            0 => return Ok(total),
            n => {
                let _ = hash.write_from(&buffer[..n]); // a hash never fails to absorb bytes
                total += n as i64;
            }
        }
    }
}

// bitrotVerify a single stream of data.
pub async fn bitrot_verify(reader: &mut (dyn AsyncRead + Unpin + Send), spec: BitrotStreamSpec, want: &[u8]) -> Result<()> {
    if spec.algo != HIGHWAY_HASH256_S {
        return bitrot_verify_whole_file(reader, spec.algo, spec.want_size, want).await;
    }

    let mut hash = spec.algo.new();
    let left = spec.want_size;

    // Calculate the size of the bitrot file and compare
    // it with the actual file size.
    if left != bitrot_shard_file_size(spec.part_size, spec.shard_size, spec.algo) {
        return Err(StorageError::FileCorrupt.into());
    }

    let mut bufp = xioutil::O_DIRECT_POOL_SMALL.get_value();
    // defer xioutil.ODirectPoolSmall.Put(bufp)
    let res = bitrot_verify_shards(reader, &mut hash, &mut bufp, left, spec.shard_size).await;
    xioutil::O_DIRECT_POOL_SMALL.put(bufp);
    res
}

// bitrotVerifyWholeFile verifies a stream of a whole-file algorithm: one hash over all `wantSize` bytes.
async fn bitrot_verify_whole_file(
    reader: &mut (dyn AsyncRead + Unpin + Send),
    algo: BitrotAlgorithm,
    want_size: i64,
    want: &[u8],
) -> Result<()> {
    let mut hash = algo.new();
    match hash_stream(&mut hash, reader, &mut vec![0u8; 32 * 1024]).await {
        Ok(n) if n == want_size => {}
        _ => {
            // Premature failure in reading the object, file is corrupt.
            return Err(StorageError::FileCorrupt.into());
        }
    }
    if hash.sum(&[]) != want {
        return Err(StorageError::FileCorrupt.into());
    }
    Ok(())
}

// bitrotVerifyShards verifies a streaming-bitrot stream: every shard is preceded by its hash.
async fn bitrot_verify_shards(
    reader: &mut (dyn AsyncRead + Unpin + Send),
    hash: &mut BitrotHash,
    bufp: &mut [u8],
    mut left: i64,
    mut shard_size: i64,
) -> Result<()> {
    let mut hash_buf = vec![0u8; hash.size()];
    while left > 0 {
        // Read expected hash...
        hash.reset();
        // Read's failing for an object of the right size means the file is corrupt.
        reader.read_exact(&mut hash_buf).await?;
        let n = hash_buf.len();
        // Subtract hash length..
        left -= n as i64;
        if left < shard_size {
            shard_size = left;
        }

        let Ok(read) = hash_stream(hash, &mut (&mut *reader).take(shard_size.max(0) as u64), bufp).await else {
            // Read's failed for object with right size, at different offsets.
            return Err(StorageError::FileCorrupt.into());
        };

        left -= read;
        if hash.sum(&[]) != hash_buf[..n] {
            return Err(StorageError::FileCorrupt.into());
        }
    }
    Ok(())
}

// Convert verify or check parts returned error to integer representation
pub fn conv_part_err_to_int(err: Option<&Error>) -> i32 {
    let err = err.map(unwrap_all);
    match err {
        None => CHECK_PART_SUCCESS,
        Some(err) => {
            let text = err.to_string();
            if text == StorageError::FileNotFound.to_string() || text == StorageError::FileVersionNotFound.to_string() {
                CHECK_PART_FILE_NOT_FOUND
            } else if text == StorageError::FileCorrupt.to_string() {
                CHECK_PART_FILE_CORRUPT
            } else if text == StorageError::VolumeNotFound.to_string() {
                CHECK_PART_VOLUME_NOT_FOUND
            } else if text == StorageError::DiskNotFound.to_string() {
                CHECK_PART_DISK_NOT_FOUND
            } else {
                CHECK_PART_UNKNOWN
            }
        }
    }
}
