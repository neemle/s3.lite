//! Relocation step: see `reloc/mod.rs`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use crate::prelude::*;
use digest::DynDigest;
use s3lite_gostd::vendor::io;
use tokio::io::{AsyncRead, AsyncReadExt};
use s3lite_kernel::domain::kernel::global_context::GlobalContext;
use s3lite_logger::internal::logger;
use crate::reloc::replication::{
    equals, replicationStatusesMap, versionPurgeStatusesMap, ReplicaStatus, ReplicaTimestamp, ReplicationReset,
    ReplicationState, ReplicationStatus, ReplicationTimestamp,
};
use crate::reloc::reserved::{ReservedMetadataPrefix, ReservedMetadataPrefixLower};
use crate::cmd::storage_datatypes::{checkPartDiskNotFound, checkPartFileCorrupt, checkPartFileNotFound, checkPartSuccess, checkPartUnknown, checkPartVolumeNotFound};
use crate::cmd::storage_errors::StorageError;
use s3lite_kernel::domain::kernel::miscutil::{ceilFrac, unwrapAll};
use s3lite_kernel::internal::ioutil as xioutil;
use const_format::concatcp;
use s3lite_bucket_rules::internal::bucket::replication;
use s3lite_kernel::domain::kernel::amztime;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as RawURLEncoding;
use base64::Engine as _;
use chrono::{TimeZone, Utc};
use once_cell::sync::Lazy;
use s3lite_gostd::vendor::msgp;
use s3lite_madmin as madmin;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

pub const tierFVID: &str = "tier-free-versionID";
pub const tierFVMarker: &str = "tier-free-marker";
pub const tierSkipFVID: &str = "tier-skip-fvid";

pub const erasureAlgorithm: &str = "rs-vandermonde";

pub static timeSentinel1970: Lazy<Timestamp> = Lazy::new(|| Timestamp::from_unix(0, 1).unwrap_or_default()); // 1970 used for special cases when xlmeta.version == 0

// hashOrder - hashes input key to return consistent
// hashed integer slice. Returned integer order is salted
// with an input key. This results in consistent order.
// NOTE: collisions are fine, we are not looking for uniqueness
// in the slices returned.
pub fn hashOrder(key: &str, cardinality: i64) -> Vec<usize> {
    if cardinality <= 0 {
        // Returns an empty int slice for cardinality < 0.
        return Vec::new();
    }

    let cardinality = cardinality as usize;
    let mut nums: Vec<usize> = vec![0; cardinality];
    let keyCrc = crc32fast::hash(key.as_bytes()); // crc32.Checksum(.., crc32.IEEETable)

    let start = (keyCrc % (cardinality as u32)) as usize;
    for i in 1..=cardinality {
        nums[i - 1] = 1 + ((start + i) % cardinality);
    }
    nums
}

// objectLockRequest is one object lock that lockObjects takes.
#[derive(Clone, Default)]
pub struct objectLockRequest {
    pub bucket: String,
    pub object: String,
    pub write: bool,
}

// HealthOptions takes input options to return specific information
#[derive(Clone, Debug, Default)]
pub struct HealthOptions {
    pub Maintenance: bool,
    pub DeploymentType: String,
    pub NoLogging: bool,
}

// anonymous struct element type of HealthResult.ESHealth
#[derive(Clone, Debug, Default)]
pub struct HealthResult_ESHealth {
    pub Maintenance: bool,
    pub PoolID: i32,
    pub SetID: i32,
    pub Healthy: bool,
    pub HealthyRead: bool,
    pub HealthyDrives: i32,
    pub HealingDrives: i32,
    pub ReadQuorum: i32,
    pub WriteQuorum: i32,
}

// HealthResult returns the current state of the system, also
// additionally with any specific heuristic information which
// was queried
#[derive(Clone, Debug, Default)]
pub struct HealthResult {
    pub Healthy: bool,
    pub HealthyRead: bool,
    pub HealingDrives: i32,
    pub ESHealth: Vec<HealthResult_ESHealth>,
    pub WriteQuorum: i32,
    pub ReadQuorum: i32,
    pub UsingDefaults: bool,
}

impl HealthResult {
    pub fn String(&self) -> String {
        let mut str = String::new();
        for (i, es) in self.ESHealth.iter().enumerate() {
            str.push_str("(Pool: ");
            str.push_str(&es.PoolID.to_string());
            str.push_str(" Set: ");
            str.push_str(&es.SetID.to_string());
            str.push_str(" Healthy: ");
            str.push_str(&es.Healthy.to_string());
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
pub type HealObjectFn = Arc<dyn Fn(String, String, String, madmin::HealScanMode) -> futures::future::BoxFuture<'static, Result<()>> + Send + Sync>;

// copyObjectPlan fixes placement before a caller prepares encrypted or compressed
// bytes. A reference can only be made in the pool holding the source version.
#[derive(Clone, Debug, Default)]
pub struct copyObjectPlan {
    pub poolIdx: i32,
    pub rewrite: bool,
}

// multipartUploadTime is shared by stored records and continuation markers.
// The time is part of the immutable upload ID, so a removed marker still
// identifies the same ordering boundary.
pub fn multipartUploadTime(uploadUUID: &str) -> Option<Timestamp> {
    if uploadUUID.len() < 38 || uploadUUID.as_bytes()[36] != b'x' {
        return None;
    }
    if !uploadUUID.is_char_boundary(36) || !uploadUUID.is_char_boundary(37) {
        return None;
    }
    if uuid::Uuid::parse_str(&uploadUUID[..36]).is_err() {
        return None;
    }
    let ns = match uploadUUID[37..].parse::<i64>() {
        Ok(ns) => ns,
        Err(_) => return None,
    };
    if ns <= 0 || ns.to_string() != uploadUUID[37..] {
        return None;
    }
    Some(Timestamp(Utc.timestamp_nanos(ns)))
}

pub fn multipartMarkerTime(uploadID: &str) -> Option<Timestamp> {
    let b = match RawURLEncoding.decode(uploadID) {
        Ok(b) => b,
        Err(_) => return None,
    };
    let s = String::from_utf8_lossy(&b).to_string();
    let (_, uploadUUID) = s.split_once('.')?;
    multipartUploadTime(uploadUUID)
}

// WalkDirOptions provides options for WalkDir operations.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct WalkDirOptions {
    // Bucket to scanner
    pub Bucket: String,

    // Directory inside the bucket.
    pub BaseDir: String,

    // Do a full recursive scan.
    pub Recursive: bool,

    // ReportNotFound will return StorageError::FileNotFound if all disks reports the BaseDir cannot be found.
    pub ReportNotFound: bool,

    // FilterPrefix will only return results with given prefix within folder.
    // Should never contain a slash.
    pub FilterPrefix: String,

    // ForwardTo will forward to the given object path.
    pub ForwardTo: String,

    // Limit the number of returned objects if > 0.
    pub Limit: i32,

    // DiskID contains the disk ID of the disk.
    // Leave empty to not check disk ID.
    pub DiskID: String,
}

impl WalkDirOptions {
    /// MarshalMsg implements msgp.Marshaler
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        let z = self;
        let mut o = b;
        o = msgp::AppendMapHeader(o, 8);
        o = msgp::AppendString(o, "Bucket");
        o = msgp::AppendString(o, (&z.Bucket));
        o = msgp::AppendString(o, "BaseDir");
        o = msgp::AppendString(o, (&z.BaseDir));
        o = msgp::AppendString(o, "Recursive");
        o = msgp::AppendBool(o, *(&z.Recursive));
        o = msgp::AppendString(o, "ReportNotFound");
        o = msgp::AppendBool(o, *(&z.ReportNotFound));
        o = msgp::AppendString(o, "FilterPrefix");
        o = msgp::AppendString(o, (&z.FilterPrefix));
        o = msgp::AppendString(o, "ForwardTo");
        o = msgp::AppendString(o, (&z.ForwardTo));
        o = msgp::AppendString(o, "Limit");
        o = msgp::AppendInt(o, (*(&z.Limit)) as i64);
        o = msgp::AppendString(o, "DiskID");
        o = msgp::AppendString(o, (&z.DiskID));
        Ok(o)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let z = self;
        let (mut zb0001, mut bts) = msgp::Wrap(msgp::ReadMapHeaderBytes(bts), &[])?;
        while zb0001 > 0 {
            zb0001 -= 1;
            let (field, rest) = msgp::Wrap(msgp::ReadMapKeyZC(bts), &[])?;
            bts = rest;
            match msgp::UnsafeString(field) {
                "Bucket" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["Bucket"])?;
                    z.Bucket = v.into();
                    bts = r;
                }
                "BaseDir" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["BaseDir"])?;
                    z.BaseDir = v.into();
                    bts = r;
                }
                "Recursive" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["Recursive"])?;
                    z.Recursive = v;
                    bts = r;
                }
                "ReportNotFound" => {
                    let (v, r) = msgp::Wrap(msgp::ReadBoolBytes(bts), &["ReportNotFound"])?;
                    z.ReportNotFound = v;
                    bts = r;
                }
                "FilterPrefix" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["FilterPrefix"])?;
                    z.FilterPrefix = v.into();
                    bts = r;
                }
                "ForwardTo" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["ForwardTo"])?;
                    z.ForwardTo = v.into();
                    bts = r;
                }
                "Limit" => {
                    let (v, r) = msgp::Wrap(msgp::ReadIntBytes(bts), &["Limit"])?;
                    z.Limit = v as _;
                    bts = r;
                }
                "DiskID" => {
                    let (v, r) = msgp::Wrap(msgp::ReadStringBytes(bts), &["DiskID"])?;
                    z.DiskID = v.into();
                    bts = r;
                }
                _ => {
                    bts = msgp::Wrap(msgp::Skip(bts), &[])?;
                }
            }
        }
        Ok(bts)
    }
}

pub static xSrvHealing: Lazy<String> = Lazy::new(|| format!("{}{}", ReservedMetadataPrefix, "healing"));
pub static xSrvDataMov: Lazy<String> = Lazy::new(|| format!("{}{}", ReservedMetadataPrefix, "data-mov"));

// getInternalReplicationState fetches internal replication state from the map m
pub fn getInternalReplicationState(m: &HashMap<String, String>) -> ReplicationState {
    let mut d = ReplicationState::default();
    for (k, v) in m.iter() {
        if equals(k, &[&format!("{}{}", ReservedMetadataPrefixLower, ReplicationTimestamp)]) {
            d.ReplicaTimeStamp = amztime::ParseReplicationTS(v).unwrap_or_default();
        } else if equals(k, &[&format!("{}{}", ReservedMetadataPrefixLower, ReplicaTimestamp)]) {
            d.ReplicaTimeStamp = amztime::ParseReplicationTS(v).unwrap_or_default();
        } else if equals(k, &[&format!("{}{}", ReservedMetadataPrefixLower, ReplicaStatus)]) {
            d.ReplicaStatus = replication::StatusType(v.clone());
        } else if equals(k, &[&format!("{}{}", ReservedMetadataPrefixLower, ReplicationStatus)]) {
            d.ReplicationStatusInternal = v.clone();
            d.Targets = replicationStatusesMap(v);
        } else if equals(k, &[VersionPurgeStatusKey]) {
            d.VersionPurgeStatusInternal = v.clone();
            d.PurgeTargets = versionPurgeStatusesMap(v);
        } else if k.starts_with(&format!("{}{}", ReservedMetadataPrefixLower, ReplicationReset)) {
            let arn = k.strip_prefix(&format!("{}-", format!("{}{}", ReservedMetadataPrefixLower, ReplicationReset))).unwrap_or(k);
            d.ResetStatusesMap.insert(arn.to_string(), v.clone());
        }
    }
    d
}

// VersionPurgeStatusKey denotes purge status in metadata
pub const VersionPurgeStatusKey: &str = concatcp!(ReservedMetadataPrefixLower, "purgestatus");

// magic HH-256 key as HH-256 hash of the first 100 decimals of π as utf-8 string with a zero key.
pub static magicHighwayHash256Key: &[u8] = b"\x4b\xe7\x34\xfa\x8e\x23\x8a\xcd\x26\x3e\x83\xe6\xbb\x96\x85\x52\x04\x0f\x93\x5d\xa3\x9f\x44\x14\x97\xe0\x9d\x13\x22\xde\x36\xa0";

/// HighwayHash-256 keyed with `magicHighwayHash256Key`; the sum is the four little endian u64 words
/// (the on-disk bitrot contract, pinned by `bitrotSelfTest`).
#[derive(Clone)]
struct HighwayBitrot {
    h: highway::HighwayHasher,
}

impl HighwayBitrot {
    fn new() -> Self {
        let mut words = [0u64; 4];
        for (w, chunk) in words.iter_mut().zip(magicHighwayHash256Key.chunks_exact(8)) {
            *w = u64::from_le_bytes(chunk.try_into().unwrap());
        }
        HighwayBitrot { h: highway::HighwayHasher::new(highway::Key(words)) }
    }
}

impl DynDigest for HighwayBitrot {
    fn update(&mut self, data: &[u8]) {
        highway::HighwayHash::append(&mut self.h, data);
    }
    fn finalize_into(self, buf: &mut [u8]) -> std::result::Result<(), digest::InvalidBufferSize> {
        let mut me = self;
        me.finalize_into_reset(buf)
    }
    fn finalize_into_reset(&mut self, out: &mut [u8]) -> std::result::Result<(), digest::InvalidBufferSize> {
        if out.len() != 32 {
            return Err(digest::InvalidBufferSize);
        }
        for (chunk, w) in out.chunks_exact_mut(8).zip(highway::HighwayHash::finalize256(self.h.clone())) {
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
    blockSize: usize,
}

impl BitrotHash {
    fn new(digest: Box<dyn DynDigest + Send>, blockSize: usize) -> Self {
        BitrotHash { digest, blockSize }
    }

    /// Write adds more data to the running hash. It never fails.
    pub fn Write(&mut self, p: &[u8]) -> Result<usize> {
        self.digest.update(p);
        Ok(p.len())
    }

    /// Sum appends the current hash to b and returns the resulting slice.
    pub fn Sum(&self, b: &[u8]) -> Vec<u8> {
        let mut out = b.to_vec();
        out.extend_from_slice(&self.digest.box_clone().finalize());
        out
    }

    pub fn Reset(&mut self) {
        self.digest.reset();
    }

    pub fn Size(&self) -> usize {
        self.digest.output_size()
    }

    pub fn BlockSize(&self) -> usize {
        self.blockSize
    }
}

// The hash absorbs everything written to it (`std::io::copy(&mut src, &mut hash)`).
impl std::io::Write for BitrotHash {
    fn write(&mut self, p: &[u8]) -> std::io::Result<usize> {
        BitrotHash::Write(self, p).map_err(std::io::Error::other)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[async_trait::async_trait]
impl io::Writer for BitrotHash {
    async fn Write(&mut self, p: &[u8]) -> Result<usize> {
        BitrotHash::Write(self, p)
    }
}

pub static bitrotAlgorithms: Lazy<HashMap<BitrotAlgorithm, &'static str>> = Lazy::new(|| {
    let mut m = HashMap::new();
    m.insert(SHA256, "sha256");
    m.insert(BLAKE2b512, "blake2b");
    m.insert(HighwayHash256, "highwayhash256");
    m.insert(HighwayHash256S, "highwayhash256S");
    m
});

impl BitrotAlgorithm {
    // New returns a new hash.Hash calculating the given bitrot algorithm.
    pub fn New(&self) -> BitrotHash {
        let a = *self;
        if a == SHA256 {
            BitrotHash::new(Box::new(sha2::Sha256::default()), 64)
        } else if a == BLAKE2b512 {
            BitrotHash::new(Box::new(blake2::Blake2b512::default()), 128)
        } else if a == HighwayHash256 {
            BitrotHash::new(Box::new(HighwayBitrot::new()), 32)
        } else if a == HighwayHash256S {
            BitrotHash::new(Box::new(HighwayBitrot::new()), 32)
        } else {
            logger::CriticalIf(&GlobalContext, Some(anyhow!("Unsupported bitrot algorithm")), &[]);
            unreachable!() // Go returns nil here
        }
    }

    // Available reports whether the given algorithm is available.
    pub fn Available(&self) -> bool {
        bitrotAlgorithms.contains_key(self)
    }

    // String returns the string identifier for a given bitrot algorithm.
    // If the algorithm is not supported String panics.
    pub fn String(&self) -> String {
        match bitrotAlgorithms.get(self) {
            Some(name) => name.to_string(),
            None => {
                logger::CriticalIf(&GlobalContext, Some(anyhow!("Unsupported bitrot algorithm")), &[]);
                String::new()
            }
        }
    }
}

impl std::fmt::Display for BitrotAlgorithm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.String())
    }
}

// NewBitrotVerifier returns a new BitrotVerifier implementing the given algorithm.
pub fn NewBitrotVerifier(algorithm: BitrotAlgorithm, checksum: Vec<u8>) -> BitrotVerifier {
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
pub fn BitrotAlgorithmFromString(s: &str) -> BitrotAlgorithm {
    let a = BitrotAlgorithm::default();
    for (alg, name) in bitrotAlgorithms.iter() {
        if *name == s {
            return *alg;
        }
    }
    a
}

/// BitrotAlgorithm specifies a algorithm used for bitrot protection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BitrotAlgorithm(pub u32);

// SHA256 represents the SHA-256 hash function
pub const SHA256: BitrotAlgorithm = BitrotAlgorithm(1 + 0);
// HighwayHash256 represents the HighwayHash-256 hash function
pub const HighwayHash256: BitrotAlgorithm = BitrotAlgorithm(1 + 1);
// HighwayHash256S represents the Streaming HighwayHash-256 hash function
pub const HighwayHash256S: BitrotAlgorithm = BitrotAlgorithm(1 + 2);
// BLAKE2b512 represents the BLAKE2b-512 hash function
pub const BLAKE2b512: BitrotAlgorithm = BitrotAlgorithm(1 + 3);

// DefaultBitrotAlgorithm is the default algorithm used for bitrot protection.
pub const DefaultBitrotAlgorithm: BitrotAlgorithm = HighwayHash256S;

impl BitrotAlgorithm {
    pub fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>> {
        Ok(msgp::AppendUint(b, self.0 as u64))
    }

    pub fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]> {
        let (v, rest) = msgp::Wrap(msgp::ReadUintBytes(bts), &[])?;
        self.0 = v as u32;
        Ok(rest)
    }
}

// ---- bitrot verification (moved from cmd::bitrot: the local drive's VerifyFile / CheckParts call it) ----

// Returns the size of the file with bitrot protection
pub fn bitrotShardFileSize(size: i64, shardSize: i64, algo: BitrotAlgorithm) -> i64 {
    if algo != HighwayHash256S {
        return size;
    }
    ceilFrac(size, shardSize) * (algo.New().Size() as i64) + size
}

// hashStream feeds everything `r` yields into `h`: the number of bytes read.
async fn hashStream<R: AsyncRead + Unpin + ?Sized>(h: &mut BitrotHash, r: &mut R, buf: &mut [u8]) -> std::io::Result<i64> {
    let mut total: i64 = 0;
    loop {
        match r.read(buf).await? {
            0 => return Ok(total),
            n => {
                let _ = h.Write(&buf[..n]); // a hash never fails to absorb bytes
                total += n as i64;
            }
        }
    }
}

// bitrotVerify a single stream of data.
pub async fn bitrotVerify<R: AsyncRead + Unpin + ?Sized>(r: &mut R, wantSize: i64, partSize: i64, algo: BitrotAlgorithm, want: &[u8], mut shardSize: i64) -> Result<()> {
    if algo != HighwayHash256S {
        let mut h = algo.New();
        match hashStream(&mut h, r, &mut vec![0u8; 32 * 1024]).await {
            Ok(n) if n == wantSize => {}
            _ => {
                // Premature failure in reading the object, file is corrupt.
                return Err(StorageError::FileCorrupt.into());
            }
        }
        if h.Sum(&[]) != want {
            return Err(StorageError::FileCorrupt.into());
        }
        return Ok(());
    }

    let mut h = algo.New();
    let mut hashBuf = vec![0u8; h.Size()];
    let mut left = wantSize;

    // Calculate the size of the bitrot file and compare
    // it with the actual file size.
    if left != bitrotShardFileSize(partSize, shardSize, algo) {
        return Err(StorageError::FileCorrupt.into());
    }

    let mut bufp = xioutil::ODirectPoolSmall.Get();
    // defer xioutil.ODirectPoolSmall.Put(bufp)
    let res = async {
        while left > 0 {
            // Read expected hash...
            h.Reset();
            // Read's failing for an object of the right size means the file is corrupt.
            r.read_exact(&mut hashBuf).await?;
            let n = hashBuf.len();
            // Subtract hash length..
            left -= n as i64;
            if left < shardSize {
                shardSize = left;
            }

            let read = match hashStream(&mut h, &mut (&mut *r).take(shardSize.max(0) as u64), &mut *bufp).await {
                Ok(read) => read,
                Err(_) => {
                    // Read's failed for object with right size, at different offsets.
                    return Err(StorageError::FileCorrupt.into());
                }
            };

            left -= read;
            if h.Sum(&[]) != hashBuf[..n] {
                return Err(StorageError::FileCorrupt.into());
            }
        }
        Ok(())
    }
    .await;
    xioutil::ODirectPoolSmall.Put(bufp);
    res
}

// Convert verify or check parts returned error to integer representation
pub fn convPartErrToInt(err: Option<Error>) -> i32 {
    let err = err.map(|e| unwrapAll(e));
    match err {
        None => checkPartSuccess,
        Some(err) => {
            let s = err.to_string();
            if s == StorageError::FileNotFound.to_string() || s == StorageError::FileVersionNotFound.to_string() {
                checkPartFileNotFound
            } else if s == StorageError::FileCorrupt.to_string() {
                checkPartFileCorrupt
            } else if s == StorageError::VolumeNotFound.to_string() {
                checkPartVolumeNotFound
            } else if s == StorageError::DiskNotFound.to_string() {
                checkPartDiskNotFound
            } else {
                checkPartUnknown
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
