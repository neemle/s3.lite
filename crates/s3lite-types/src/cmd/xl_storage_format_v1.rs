//! PORT OF go-src/cmd/xl-storage-format-v1.go (279 lines)
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::cmd::httprange::HTTPRangeSpecMethods;
use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::storage_errors::StorageError;
use crate::cmd::subsys_log::internal_log_if;
use crate::cmd::xl_storage_format_utils::hash_deterministic_string;
use crate::cmd::xl_storage_format_v2::{meta_data_pool_get, meta_data_pool_put};
use crate::prelude::{Error, Result};
use crate::reloc::erasure::bitrot_algorithm_from_string;
use crate::reloc::usage_cache::LegacyUsageCache;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::collections::HashMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

// XL constants.
// XL metadata file carries per object metadata.
pub const XL_STORAGE_FORMAT_FILE_V1: &str = "xl.json";

impl XlMetaV1Object {
    /// Valid - tells us if the format is sane by validating
    /// format version and erasure coding information.
    pub fn valid(&self) -> bool {
        let xl_meta_v1_object = self;
        is_xl_meta_format_valid(&xl_meta_v1_object.version, &xl_meta_v1_object.format) &&
            is_xl_meta_erasure_info_valid(xl_meta_v1_object.erasure.data_blocks, xl_meta_v1_object.erasure.parity_blocks)
    }
}

/// Verifies if the backend format metadata is sane by validating
/// the version string and format style.
pub(crate) fn is_xl_meta_format_valid(version: &str, format: &str) -> bool {
    (version == XL_META_VERSION101 ||
        version == XL_META_VERSION100) &&
        format == XL_META_FORMAT
}

/// Verifies if the backend format metadata is sane by validating
/// the ErasureInfo, i.e. data and parity blocks.
pub(crate) fn is_xl_meta_erasure_info_valid(data: usize, parity: usize) -> bool {
    (data >= parity) && (data > 0)
}

//msgp:clearomitted

//go:generate msgp -file=$GOFILE -unexported

/// s3.lite release tag for current object `xl.meta` (anonymous struct in Go).
// Go's json.Unmarshal leaves a missing key at its zero value (older xl.json files lack some keys)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
#[serde(rename = "xlMetaV1ObjectSrv")]
pub struct XlMetaV1ObjectSrv {
    #[serde(rename = "release")]
    pub release: String,
}

/// A xlMetaV1Object represents `xl.meta` metadata header.
// Go's json.Unmarshal leaves a missing key at its zero value (older xl.json files lack some keys)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
#[serde(rename = "xlMetaV1Object")]
pub struct XlMetaV1Object {
    #[serde(rename = "version")]
    pub version: String, // Version of the current `xl.meta`.
    #[serde(rename = "format")]
    pub format: String, // Format of the current `xl.meta`.
    #[serde(rename = "stat")]
    pub stat: StatInfo, // Stat of the current object `xl.meta`.
    // Erasure coded info for the current object `xl.meta`.
    #[serde(rename = "erasure")]
    pub erasure: ErasureInfo,
    // s3.lite release tag for current object `xl.meta`.
    #[serde(rename = "minio")]
    pub srv: XlMetaV1ObjectSrv,
    // Metadata map for current object `xl.meta`.
    #[serde(rename = "meta", default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<HashMap<String, String>>,
    // Captures all the individual object `xl.meta`.
    #[serde(rename = "parts", default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<ObjectPartInfo>,

    // Dummy values used for legacy use cases.
    #[serde(rename = "versionId", default, skip_serializing_if = "String::is_empty")]
    pub version_id: String,
    #[serde(rename = "dataDir", default, skip_serializing_if = "String::is_empty")]
    pub data_dir: String, // always points to "legacy"
}

/// StatInfo - carries stat information of the object.
// Go's json.Unmarshal leaves a missing key at its zero value (older xl.json files lack some keys)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StatInfo {
    #[serde(rename = "size")]
    pub size: i64, // Size of the object `xl.meta`.
    #[serde(rename = "modTime")]
    pub mod_time: Timestamp, // ModTime of the object `xl.meta`.
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "dir")]
    pub dir: bool,
    #[serde(rename = "mode")]
    pub mode: u32,
}

/// ErasureInfo holds erasure coding and bitrot related information.
// Go's json.Unmarshal leaves a missing key at its zero value (older xl.json files lack some keys)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ErasureInfo {
    // Algorithm is the string representation of erasure-coding-algorithm
    #[serde(rename = "algorithm")]
    pub algorithm: String,
    // DataBlocks is the number of data blocks for erasure-coding
    #[serde(rename = "data")]
    pub data_blocks: usize,
    // ParityBlocks is the number of parity blocks for erasure-coding
    #[serde(rename = "parity")]
    pub parity_blocks: usize,
    // BlockSize is the size of one erasure-coded block
    #[serde(rename = "blockSize")]
    pub block_size: i64,
    // Index is the index of the current disk
    #[serde(rename = "index")]
    pub index: usize,
    // Distribution is the distribution of the data and parity blocks
    #[serde(rename = "distribution")]
    pub distribution: Vec<usize>,
    // Checksums holds all bitrot checksums of all erasure encoded blocks
    #[serde(rename = "checksum", default, skip_serializing_if = "Vec::is_empty")]
    pub checksums: Vec<ChecksumInfo>,
}

impl ErasureInfo {
    /// Equal equates current erasure info with newer erasure info.
    /// returns false if one of the following check fails
    /// - erasure algorithm is different
    /// - data blocks are different
    /// - parity blocks are different
    /// - block size is different
    /// - distribution array size is different
    /// - distribution indexes are different
    pub fn equal(&self, nei: &ErasureInfo) -> bool {
        let ei = self;
        if ei.algorithm != nei.algorithm {
            return false;
        }
        if ei.data_blocks != nei.data_blocks {
            return false;
        }
        if ei.parity_blocks != nei.parity_blocks {
            return false;
        }
        if ei.block_size != nei.block_size {
            return false;
        }
        if ei.distribution.len() != nei.distribution.len() {
            return false;
        }
        for (i, ecindex) in ei.distribution.iter().enumerate() {
            if *ecindex != nei.distribution[i] {
                return false;
            }
        }
        true
    }
}

pub use crate::reloc::erasure::{BitrotAlgorithm, DEFAULT_BITROT_ALGORITHM, BLAKE2B512, HIGHWAY_HASH256, HIGHWAY_HASH256_S, SHA256};

/// ObjectPartInfo Info of each part kept in the multipart metadata
/// file after CompleteMultipartUpload() is called.
// Go's json.Unmarshal leaves a missing key at its zero value (older xl.json files lack some keys)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ObjectPartInfo {
    // msg:"e"
    #[serde(rename = "etag", alias = "e", default, skip_serializing_if = "String::is_empty")]
    pub e_tag: String,
    // msg:"n"
    #[serde(rename = "number", alias = "n")]
    pub number: usize,
    // msg:"s"
    #[serde(rename = "size", alias = "s")]
    pub size: i64, // Size of the part on the disk.
    // msg:"as"
    #[serde(rename = "actualSize", alias = "as")]
    pub actual_size: i64, // Original size of the part without compression or encryption bytes.
    // msg:"mt"
    #[serde(rename = "modTime", alias = "mt")]
    pub mod_time: Timestamp, // Date and time at which the part was uploaded.
    // msg:"i,omitempty"
    #[serde(rename = "index", alias = "i", default, skip_serializing_if = "Vec::is_empty")]
    pub index: Vec<u8>,
    // msg:"crc,omitempty"
    #[serde(rename = "crc", default, skip_serializing_if = "Option::is_none")]
    pub checksums: Option<HashMap<String, String>>, // Content Checksums
    // msg:"err,omitempty"
    #[serde(rename = "error", alias = "err", default, skip_serializing_if = "String::is_empty")]
    pub error: String, // only set while reading part meta from drive.
}

/// ChecksumInfo - carries checksums of individual scattered parts per disk.
#[derive(Clone, Debug, Default)]
pub struct ChecksumInfo {
    pub part_number: usize,
    pub algorithm: BitrotAlgorithm,
    pub hash: Vec<u8>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename = "checksumInfoJSON")]
pub(crate) struct ChecksumInfoJSON {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "algorithm")]
    pub algorithm: String,
    #[serde(rename = "hash", default, skip_serializing_if = "String::is_empty")]
    pub hash: String,
}

impl ChecksumInfo {

    /// UnmarshalJSON - custom checksum info unmarshaller
    pub fn unmarshal_json(&mut self, data: &[u8]) -> Result<()> {
        let info: ChecksumInfoJSON = serde_json::from_slice(data)?;
        self.set_from_json(info)
    }

    /// The checksum that its JSON form describes.
    fn set_from_json(&mut self, info: ChecksumInfoJSON) -> Result<()> {
        let checksum_info = self;
        let sum = hex::decode(&info.hash)?;
        checksum_info.algorithm = bitrot_algorithm_from_string(&info.algorithm);
        checksum_info.hash = sum;
        // fmt.Sscanf(info.Name, "part.%d", &c.PartNumber)
        match info.name.strip_prefix("part.") {
            Some(n) => {
                checksum_info.part_number = n.parse::<usize>()?;
            }
            None => {
                return Err(anyhow::anyhow!("input does not match format"));
            }
        }

        if !checksum_info.algorithm.available() {
            internal_log_if(&GLOBAL_CONTEXT, Error::from(StorageError::BitrotHashAlgoInvalid), &[]);
            return Err(StorageError::BitrotHashAlgoInvalid.into());
        }
        Ok(())
    }
}

impl Serialize for ChecksumInfo {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let info = ChecksumInfoJSON {
            name: format!("part.{}", self.part_number),
            algorithm: self.algorithm.string(),
            hash: hex::encode(&self.hash),
        };
        info.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ChecksumInfo {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let info = ChecksumInfoJSON::deserialize(deserializer)?;
        let mut checksum_info = ChecksumInfo::default();
        checksum_info.set_from_json(info).map_err(|error| serde::de::Error::custom(error.to_string()))?;
        Ok(checksum_info)
    }
}

// constant and shouldn't be changed.
pub const LEGACY_DATA_DIR: &str = "legacy";

impl XlMetaV1Object {
    /// The FileInfo of an object that is valid.
    pub(crate) fn file_info(&self, volume: &str, path: &str) -> FileInfo {
        let xl_meta_v1_object = self;
        FileInfo {
            volume: volume.to_string(),
            name: path.to_string(),
            mod_time: xl_meta_v1_object.stat.mod_time.clone(),
            size: xl_meta_v1_object.stat.size,
            metadata: xl_meta_v1_object.logical_meta(),
            parts: xl_meta_v1_object.parts.clone(),
            erasure: xl_meta_v1_object.erasure.clone(),
            version_id: xl_meta_v1_object.version_id.clone(),
            data_dir: xl_meta_v1_object.data_dir.clone(),
            xlv1: true,
            num_versions: 1,
            ..Default::default()
        }
    }

    /// Signature will return a signature that is expected to be the same across all disks.
    pub fn signature(&self) -> [u8; 4] {
        let xl_meta_v1_object = self;
        // Shallow copy
        let mut copy = xl_meta_v1_object.clone();
        // Zero unimportant fields
        copy.erasure.index = 0;
        copy.srv.release = String::new();
        let mut crc = hash_deterministic_string(copy.meta.iter().flatten());
        copy.meta = None;

        let bytes = copy.encode_msg(meta_data_pool_get());
        crc ^= xxhash_rust::xxh64::xxh64(&bytes, 0);
        meta_data_pool_put(bytes);

        // Combine upper and lower part
        let temporary: [u8; 4] = ((crc ^ (crc >> 32)) as u32).to_le_bytes();
        temporary
    }
}

// XL metadata constants.
// XL meta version.
pub(crate) const XL_META_VERSION101: &str = "1.0.1";

// XL meta version.
pub(crate) const XL_META_VERSION100: &str = "1.0.0";

// XL meta format string.
pub(crate) const XL_META_FORMAT: &str = "xl";
