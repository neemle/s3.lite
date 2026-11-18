//! Relocation step: see `reloc/mod.rs`.
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::prelude::*;
use digest::DynDigest;
use tokio::io::{AsyncRead, AsyncReadExt};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_logger::internal::logger;
use crate::reloc::replication::{
    equals, replication_statuses_map, version_purge_statuses_map, REPLICA_STATUS, REPLICA_TIMESTAMP, REPLICATION_RESET,
    ReplicationState, REPLICATION_STATUS, REPLICATION_TIMESTAMP,
};
use crate::reloc::reserved::{RESERVED_METADATA_PREFIX, RESERVED_METADATA_PREFIX_LOWER};
use crate::cmd::storage_datatypes::{CHECK_PART_DISK_NOT_FOUND, CHECK_PART_FILE_CORRUPT, CHECK_PART_FILE_NOT_FOUND, CHECK_PART_SUCCESS, CHECK_PART_UNKNOWN, CHECK_PART_VOLUME_NOT_FOUND};
use crate::cmd::storage_errors::StorageError;
use s3lite_kernel::domain::kernel::miscutil::{ceil_frac, unwrap_all};
use s3lite_kernel::internal::ioutil as xioutil;
use const_format::concatcp;
use s3lite_bucket_rules::internal::bucket::replication;
use s3lite_kernel::domain::kernel::amztime;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as RawURLEncoding;
use chrono::{TimeZone, Utc};
use std::sync::LazyLock;
use s3lite_msgp as msgp;
use super::msgp_read::{read_field, read_map_fields};
use s3lite_admin_types as admin_types;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

pub const TIER_FVID: &str = "tier-free-versionID";
pub const TIER_FV_MARKER: &str = "tier-free-marker";
pub const TIER_SKIP_FVID: &str = "tier-skip-fvid";

pub const ERASURE_ALGORITHM: &str = "rs-vandermonde";

pub static TIME_SENTINEL1970: LazyLock<Timestamp> = LazyLock::new(|| Timestamp::from_unix(0, 1).unwrap_or_default()); // 1970 used for special cases when xlmeta.version == 0

// hashOrder - hashes input key to return consistent
// hashed integer slice. Returned integer order is salted
// with an input key. This results in consistent order.
// NOTE: collisions are fine, we are not looking for uniqueness
// in the slices returned.
pub fn hash_order(key: &str, cardinality: i64) -> Vec<usize> {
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

// objectLockRequest is one object lock that lockObjects takes.
#[derive(Clone, Default)]
pub struct ObjectLockRequest {
    pub bucket: String,
    pub object: String,
    pub write: bool,
}

// HealthOptions takes input options to return specific information
#[derive(Clone, Debug, Default)]
pub struct HealthOptions {
    pub maintenance: bool,
    pub deployment_type: String,
    pub no_logging: bool,
}

// anonymous struct element type of HealthResult.ESHealth
#[derive(Clone, Debug, Default)]
pub struct HealthResultESHealth {
    pub maintenance: bool,
    pub pool_id: i32,
    pub set_id: i32,
    pub healthy: bool,
    pub healthy_read: bool,
    pub healthy_drives: i32,
    pub healing_drives: i32,
    pub read_quorum: i32,
    pub write_quorum: i32,
}

// HealthResult returns the current state of the system, also
// additionally with any specific heuristic information which
// was queried
#[derive(Clone, Debug, Default)]
pub struct HealthResult {
    pub healthy: bool,
    pub healthy_read: bool,
    pub healing_drives: i32,
    pub es_health: Vec<HealthResultESHealth>,
    pub write_quorum: i32,
    pub read_quorum: i32,
    pub using_defaults: bool,
}

impl HealthResult {
    pub fn string(&self) -> String {
        let mut str = String::new();
        for (i, es) in self.es_health.iter().enumerate() {
            str.push_str("(Pool: ");
            str.push_str(&es.pool_id.to_string());
            str.push_str(" Set: ");
            str.push_str(&es.set_id.to_string());
            str.push_str(" Healthy: ");
            str.push_str(&es.healthy.to_string());
            if i == 0 {
                str.push_str(")");
            } else {
                str.push_str(") | ");
            }
        }
        str
    }
}

// HealObjectFn closure function heals the object.
pub type HealObjectFn = Arc<dyn Fn(String, String, String, admin_types::HealScanMode) -> futures::future::BoxFuture<'static, Result<()>> + Send + Sync>;

// copyObjectPlan fixes placement before a caller prepares encrypted or compressed
// bytes. A reference can only be made in the pool holding the source version.
#[derive(Clone, Debug, Default)]
pub struct CopyObjectPlan {
    pub pool_idx: i32,
    pub rewrite: bool,
}

// multipartUploadTime is shared by stored records and continuation markers.
// The time is part of the immutable upload ID, so a removed marker still
// identifies the same ordering boundary.
pub fn multipart_upload_time(upload_uuid: &str) -> Option<Timestamp> {
    if upload_uuid.len() < 38 || upload_uuid.as_bytes()[36] != b'x' {
        return None;
    }
    if !upload_uuid.is_char_boundary(36) || !upload_uuid.is_char_boundary(37) {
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

// WalkDirOptions provides options for WalkDir operations.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct WalkDirOptions {
    // Bucket to scanner
    #[serde(rename = "Bucket")]
    pub bucket: String,

    // Directory inside the bucket.
    #[serde(rename = "BaseDir")]
    pub base_dir: String,

    // Do a full recursive scan.
    #[serde(rename = "Recursive")]
    pub recursive: bool,

    // ReportNotFound will return StorageError::FileNotFound if all disks reports the BaseDir cannot be found.
    #[serde(rename = "ReportNotFound")]
    pub report_not_found: bool,

    // FilterPrefix will only return results with given prefix within folder.
    // Should never contain a slash.
    #[serde(rename = "FilterPrefix")]
    pub filter_prefix: String,

    // ForwardTo will forward to the given object path.
    #[serde(rename = "ForwardTo")]
    pub forward_to: String,

    // Limit the number of returned objects if > 0.
    #[serde(rename = "Limit")]
    pub limit: i32,

    // DiskID contains the disk ID of the disk.
    // Leave empty to not check disk ID.
    #[serde(rename = "DiskID")]
    pub disk_id: String,
}

impl WalkDirOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut remaining = bytes;
        remaining = msgp::append_map_header(remaining, 8);
        remaining = msgp::append_string(remaining, "Bucket");
        remaining = msgp::append_string(remaining, &z.bucket);
        remaining = msgp::append_string(remaining, "BaseDir");
        remaining = msgp::append_string(remaining, &z.base_dir);
        remaining = msgp::append_string(remaining, "Recursive");
        remaining = msgp::append_bool(remaining, *(&z.recursive));
        remaining = msgp::append_string(remaining, "ReportNotFound");
        remaining = msgp::append_bool(remaining, *(&z.report_not_found));
        remaining = msgp::append_string(remaining, "FilterPrefix");
        remaining = msgp::append_string(remaining, &z.filter_prefix);
        remaining = msgp::append_string(remaining, "ForwardTo");
        remaining = msgp::append_string(remaining, &z.forward_to);
        remaining = msgp::append_string(remaining, "Limit");
        remaining = msgp::append_int(remaining, (*(&z.limit)) as i64);
        remaining = msgp::append_string(remaining, "DiskID");
        remaining = msgp::append_string(remaining, &z.disk_id);
        Ok(remaining)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        read_map_fields(bytes, |field, bytes| match field {
            "Bucket" => read_field(bytes, &["Bucket"], msgp::read_string_bytes, |value| z.bucket = value.into()),
            "BaseDir" => read_field(bytes, &["BaseDir"], msgp::read_string_bytes, |value| z.base_dir = value.into()),
            "Recursive" => read_field(bytes, &["Recursive"], msgp::read_bool_bytes, |value| z.recursive = value),
            "ReportNotFound" => read_field(bytes, &["ReportNotFound"], msgp::read_bool_bytes, |value| z.report_not_found = value),
            "FilterPrefix" => read_field(bytes, &["FilterPrefix"], msgp::read_string_bytes, |value| z.filter_prefix = value.into()),
            "ForwardTo" => read_field(bytes, &["ForwardTo"], msgp::read_string_bytes, |value| z.forward_to = value.into()),
            "Limit" => read_field(bytes, &["Limit"], msgp::read_int_bytes, |value| z.limit = value as _),
            "DiskID" => read_field(bytes, &["DiskID"], msgp::read_string_bytes, |value| z.disk_id = value.into()),
            _ => msgp::wrap(msgp::skip(bytes), &[]),
        })
    }
}

pub static X_SRV_HEALING: LazyLock<String> = LazyLock::new(|| format!("{}{}", RESERVED_METADATA_PREFIX, "healing"));
pub static X_SRV_DATA_MOV: LazyLock<String> = LazyLock::new(|| format!("{}{}", RESERVED_METADATA_PREFIX, "data-mov"));

// getInternalReplicationState fetches internal replication state from the map m
pub fn parse_internal_replication_state(map: &HashMap<String, String>) -> ReplicationState {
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

// VersionPurgeStatusKey denotes purge status in metadata
pub const VERSION_PURGE_STATUS_KEY: &str = concatcp!(RESERVED_METADATA_PREFIX_LOWER, "purgestatus");

// magic HH-256 key as HH-256 hash of the first 100 decimals of π as utf-8 string with a zero key.
pub static MAGIC_HIGHWAY_HASH256_KEY: &[u8] = b"\x4b\xe7\x34\xfa\x8e\x23\x8a\xcd\x26\x3e\x83\xe6\xbb\x96\x85\x52\x04\x0f\x93\x5d\xa3\x9f\x44\x14\x97\xe0\x9d\x13\x22\xde\x36\xa0";

/// HighwayHash-256 keyed with `magicHighwayHash256Key`; the sum is the four little endian u64 words
/// (the on-disk bitrot contract, pinned by `bitrotSelfTest`).
#[derive(Clone)]
struct HighwayBitrot {
    hasher: highway::HighwayHasher,
}

impl HighwayBitrot {
    fn new() -> Self {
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

/// BitrotHash is the streaming checksum of one bitrot algorithm. `Sum` leaves the running state untouched; the
/// block size is only needed by the bitrot self test.
pub struct BitrotHash {
    digest: Box<dyn DynDigest + Send>,
    block_size: usize,
}

impl BitrotHash {
    fn new(digest: Box<dyn DynDigest + Send>, block_size: usize) -> Self {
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

pub static BITROT_ALGORITHMS: LazyLock<HashMap<BitrotAlgorithm, &'static str>> = LazyLock::new(|| {
    let mut map = HashMap::new();
    map.insert(SHA256, "sha256");
    map.insert(BLAKE2B512, "blake2b");
    map.insert(HIGHWAY_HASH256, "highwayhash256");
    map.insert(HIGHWAY_HASH256_S, "highwayhash256S");
    map
});

impl BitrotAlgorithm {
    // New returns a new hash.Hash calculating the given bitrot algorithm.
    pub fn new(&self) -> BitrotHash {
        let bitrot_algorithm = *self;
        if bitrot_algorithm == SHA256 {
            BitrotHash::new(Box::new(sha2::Sha256::default()), 64)
        } else if bitrot_algorithm == BLAKE2B512 {
            BitrotHash::new(Box::new(blake2::Blake2b512::default()), 128)
        } else if bitrot_algorithm == HIGHWAY_HASH256 {
            BitrotHash::new(Box::new(HighwayBitrot::new()), 32)
        } else if bitrot_algorithm == HIGHWAY_HASH256_S {
            BitrotHash::new(Box::new(HighwayBitrot::new()), 32)
        } else {
            logger::critical_if(&GLOBAL_CONTEXT, Some(anyhow!("Unsupported bitrot algorithm")), &[]);
            unreachable!() // Go returns nil here
        }
    }

    // Available reports whether the given algorithm is available.
    pub fn available(&self) -> bool {
        BITROT_ALGORITHMS.contains_key(self)
    }

    // String returns the string identifier for a given bitrot algorithm.
    // If the algorithm is not supported String panics.
    pub fn string(&self) -> String {
        match BITROT_ALGORITHMS.get(self) {
            Some(name) => name.to_string(),
            None => {
                logger::critical_if(&GLOBAL_CONTEXT, Some(anyhow!("Unsupported bitrot algorithm")), &[]);
                String::new()
            }
        }
    }
}

impl std::fmt::Display for BitrotAlgorithm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}

// NewBitrotVerifier returns a new BitrotVerifier implementing the given algorithm.
pub fn new_bitrot_verifier(algorithm: BitrotAlgorithm, checksum: Vec<u8>) -> BitrotVerifier {
    BitrotVerifier { algorithm: algorithm, sum: checksum }
}

// BitrotVerifier can be used to verify protected data.
#[derive(Clone, Debug, Default)]
pub struct BitrotVerifier {
    pub algorithm: BitrotAlgorithm,
    pub sum: Vec<u8>,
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

/// BitrotAlgorithm specifies a algorithm used for bitrot protection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BitrotAlgorithm(pub u32);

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

impl BitrotAlgorithm {
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(msgp::append_uint(bytes, self.0 as u64))
    }

    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let (value, rest) = msgp::wrap(msgp::read_uint_bytes(bytes), &[])?;
        self.0 = value as u32;
        Ok(rest)
    }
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
async fn hash_stream<R: AsyncRead + Unpin + ?Sized>(hash: &mut BitrotHash, reader: &mut R, buffer: &mut [u8]) -> std::io::Result<i64> {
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

// BitrotStreamSpec describes the stream `bitrotVerify` checks: the expected file size, the part and shard sizes it
// was written with and the algorithm.
pub struct BitrotStreamSpec {
    pub want_size: i64,
    pub part_size: i64,
    pub shard_size: i64,
    pub algo: BitrotAlgorithm,
}

// bitrotVerify a single stream of data.
pub async fn bitrot_verify<R: AsyncRead + Unpin + ?Sized>(reader: &mut R, spec: BitrotStreamSpec, want: &[u8]) -> Result<()> {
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
async fn bitrot_verify_whole_file<R: AsyncRead + Unpin + ?Sized>(
    reader: &mut R,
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
async fn bitrot_verify_shards<R: AsyncRead + Unpin + ?Sized>(
    reader: &mut R,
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

// Failures of moving object data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum DataMovementError {
    #[error("another pool holds a newer copy")]
    DataMovementSuperseded,
}
