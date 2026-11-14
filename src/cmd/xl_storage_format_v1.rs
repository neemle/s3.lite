//! PORT OF go-src/cmd/xl-storage-format-v1.go (279 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::collections::HashMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

// XL constants.
// XL metadata file carries per object metadata.
pub const xlStorageFormatFileV1: &str = "xl.json";

impl xlMetaV1Object {
    /// Valid - tells us if the format is sane by validating
    /// format version and erasure coding information.
    pub fn valid(&self) -> bool {
        let m = self;
        isXLMetaFormatValid(&m.Version, &m.Format) &&
            isXLMetaErasureInfoValid(m.Erasure.DataBlocks, m.Erasure.ParityBlocks)
    }
}

/// Verifies if the backend format metadata is sane by validating
/// the version string and format style.
pub fn isXLMetaFormatValid(version: &str, format: &str) -> bool {
    (version == xlMetaVersion101 ||
        version == xlMetaVersion100) &&
        format == xlMetaFormat
}

/// Verifies if the backend format metadata is sane by validating
/// the ErasureInfo, i.e. data and parity blocks.
pub fn isXLMetaErasureInfoValid(data: usize, parity: usize) -> bool {
    (data >= parity) && (data > 0) && (parity >= 0)
}

//msgp:clearomitted

//go:generate msgp -file=$GOFILE -unexported

/// s3.lite release tag for current object `xl.meta` (anonymous struct in Go).
// Go's json.Unmarshal leaves a missing key at its zero value (older xl.json files lack some keys)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct xlMetaV1ObjectMinio {
    #[serde(rename = "release")]
    pub Release: String,
}

/// A xlMetaV1Object represents `xl.meta` metadata header.
// Go's json.Unmarshal leaves a missing key at its zero value (older xl.json files lack some keys)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct xlMetaV1Object {
    #[serde(rename = "version")]
    pub Version: String, // Version of the current `xl.meta`.
    #[serde(rename = "format")]
    pub Format: String, // Format of the current `xl.meta`.
    #[serde(rename = "stat")]
    pub Stat: StatInfo, // Stat of the current object `xl.meta`.
    // Erasure coded info for the current object `xl.meta`.
    #[serde(rename = "erasure")]
    pub Erasure: ErasureInfo,
    // s3.lite release tag for current object `xl.meta`.
    #[serde(rename = "minio")]
    pub Minio: xlMetaV1ObjectMinio,
    // Metadata map for current object `xl.meta`.
    #[serde(rename = "meta", default, skip_serializing_if = "Option::is_none")]
    pub Meta: Option<HashMap<String, String>>,
    // Captures all the individual object `xl.meta`.
    #[serde(rename = "parts", default, skip_serializing_if = "Vec::is_empty")]
    pub Parts: Vec<ObjectPartInfo>,

    // Dummy values used for legacy use cases.
    #[serde(rename = "versionId", default, skip_serializing_if = "String::is_empty")]
    pub VersionID: String,
    #[serde(rename = "dataDir", default, skip_serializing_if = "String::is_empty")]
    pub DataDir: String, // always points to "legacy"
}

/// StatInfo - carries stat information of the object.
// Go's json.Unmarshal leaves a missing key at its zero value (older xl.json files lack some keys)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StatInfo {
    #[serde(rename = "size")]
    pub Size: i64, // Size of the object `xl.meta`.
    #[serde(rename = "modTime")]
    pub ModTime: crate::domain::kernel::gotime::Time, // ModTime of the object `xl.meta`.
    #[serde(rename = "name")]
    pub Name: String,
    #[serde(rename = "dir")]
    pub Dir: bool,
    #[serde(rename = "mode")]
    pub Mode: u32,
}

/// ErasureInfo holds erasure coding and bitrot related information.
// Go's json.Unmarshal leaves a missing key at its zero value (older xl.json files lack some keys)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ErasureInfo {
    // Algorithm is the string representation of erasure-coding-algorithm
    #[serde(rename = "algorithm")]
    pub Algorithm: String,
    // DataBlocks is the number of data blocks for erasure-coding
    #[serde(rename = "data")]
    pub DataBlocks: usize,
    // ParityBlocks is the number of parity blocks for erasure-coding
    #[serde(rename = "parity")]
    pub ParityBlocks: usize,
    // BlockSize is the size of one erasure-coded block
    #[serde(rename = "blockSize")]
    pub BlockSize: i64,
    // Index is the index of the current disk
    #[serde(rename = "index")]
    pub Index: usize,
    // Distribution is the distribution of the data and parity blocks
    #[serde(rename = "distribution")]
    pub Distribution: Vec<usize>,
    // Checksums holds all bitrot checksums of all erasure encoded blocks
    #[serde(rename = "checksum", default, skip_serializing_if = "Vec::is_empty")]
    pub Checksums: Vec<ChecksumInfo>,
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
    pub fn Equal(&self, nei: &ErasureInfo) -> bool {
        let ei = self;
        if ei.Algorithm != nei.Algorithm {
            return false;
        }
        if ei.DataBlocks != nei.DataBlocks {
            return false;
        }
        if ei.ParityBlocks != nei.ParityBlocks {
            return false;
        }
        if ei.BlockSize != nei.BlockSize {
            return false;
        }
        if ei.Distribution.len() != nei.Distribution.len() {
            return false;
        }
        for (i, ecindex) in ei.Distribution.iter().enumerate() {
            if *ecindex != nei.Distribution[i] {
                return false;
            }
        }
        true
    }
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

/// ObjectPartInfo Info of each part kept in the multipart metadata
/// file after CompleteMultipartUpload() is called.
// Go's json.Unmarshal leaves a missing key at its zero value (older xl.json files lack some keys)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ObjectPartInfo {
    // msg:"e"
    #[serde(rename = "etag", alias = "e", default, skip_serializing_if = "String::is_empty")]
    pub ETag: String,
    // msg:"n"
    #[serde(rename = "number", alias = "n")]
    pub Number: usize,
    // msg:"s"
    #[serde(rename = "size", alias = "s")]
    pub Size: i64, // Size of the part on the disk.
    // msg:"as"
    #[serde(rename = "actualSize", alias = "as")]
    pub ActualSize: i64, // Original size of the part without compression or encryption bytes.
    // msg:"mt"
    #[serde(rename = "modTime", alias = "mt")]
    pub ModTime: crate::domain::kernel::gotime::Time, // Date and time at which the part was uploaded.
    // msg:"i,omitempty"
    #[serde(rename = "index", alias = "i", default, skip_serializing_if = "Vec::is_empty")]
    pub Index: Vec<u8>,
    // msg:"crc,omitempty"
    #[serde(rename = "crc", default, skip_serializing_if = "Option::is_none")]
    pub Checksums: Option<HashMap<String, String>>, // Content Checksums
    // msg:"err,omitempty"
    #[serde(rename = "error", alias = "err", default, skip_serializing_if = "String::is_empty")]
    pub Error: String, // only set while reading part meta from drive.
}

/// ChecksumInfo - carries checksums of individual scattered parts per disk.
#[derive(Clone, Debug, Default)]
pub struct ChecksumInfo {
    pub PartNumber: usize,
    pub Algorithm: BitrotAlgorithm,
    pub Hash: Vec<u8>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct checksumInfoJSON {
    #[serde(rename = "name")]
    pub Name: String,
    #[serde(rename = "algorithm")]
    pub Algorithm: String,
    #[serde(rename = "hash", default, skip_serializing_if = "String::is_empty")]
    pub Hash: String,
}

impl ChecksumInfo {
    /// MarshalJSON marshals the ChecksumInfo struct
    pub fn MarshalJSON(&self) -> Result<Vec<u8>> {
        let c = self;
        let info = checksumInfoJSON {
            Name: format!("part.{}", c.PartNumber),
            Algorithm: c.Algorithm.String(),
            Hash: hex::encode(&c.Hash),
        };
        Ok(serde_json::to_vec(&info)?)
    }

    /// UnmarshalJSON - custom checksum info unmarshaller
    pub fn UnmarshalJSON(&mut self, data: &[u8]) -> Result<()> {
        let c = self;
        let info: checksumInfoJSON = serde_json::from_slice(data)?;
        let sum = hex::decode(&info.Hash)?;
        c.Algorithm = BitrotAlgorithmFromString(&info.Algorithm);
        c.Hash = sum;
        // fmt.Sscanf(info.Name, "part.%d", &c.PartNumber)
        match info.Name.strip_prefix("part.") {
            Some(n) => {
                c.PartNumber = n.parse::<usize>()?;
            }
            None => {
                return Err(anyhow::anyhow!("input does not match format"));
            }
        }

        if !c.Algorithm.Available() {
            internalLogIf(&GlobalContext, Error::from(errBitrotHashAlgoInvalid.clone()), &[]);
            return Err(errBitrotHashAlgoInvalid.clone().into());
        }
        Ok(())
    }
}

impl Serialize for ChecksumInfo {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let info = checksumInfoJSON {
            Name: format!("part.{}", self.PartNumber),
            Algorithm: self.Algorithm.String(),
            Hash: hex::encode(&self.Hash),
        };
        info.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ChecksumInfo {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let info = checksumInfoJSON::deserialize(deserializer)?;
        let mut c = ChecksumInfo::default();
        let data = serde_json::to_vec(&info).map_err(serde::de::Error::custom)?;
        c.UnmarshalJSON(&data).map_err(|e| serde::de::Error::custom(e.to_string()))?;
        Ok(c)
    }
}

// constant and shouldn't be changed.
pub const legacyDataDir: &str = "legacy";

impl xlMetaV1Object {
    pub fn ToFileInfo(&self, volume: &str, path: &str) -> Result<FileInfo> {
        let m = self;
        if !m.valid() {
            return Err(errFileCorrupt.clone().into());
        }

        let fi = FileInfo {
            Volume: volume.to_string(),
            Name: path.to_string(),
            ModTime: m.Stat.ModTime.clone(),
            Size: m.Stat.Size,
            Metadata: m.Meta.clone().unwrap_or_default(),
            Parts: m.Parts.clone(),
            Erasure: m.Erasure.clone(),
            VersionID: m.VersionID.clone(),
            DataDir: m.DataDir.clone(),
            XLV1: true,
            NumVersions: 1,
            ..Default::default()
        };

        Ok(fi)
    }

    /// Signature will return a signature that is expected to be the same across all disks.
    pub fn Signature(&self) -> [u8; 4] {
        let m = self;
        // Shallow copy
        let mut c = m.clone();
        // Zero unimportant fields
        c.Erasure.Index = 0;
        c.Minio.Release = String::new();
        let mut crc = hashDeterministicString(c.Meta.iter().flatten());
        c.Meta = None;

        if let Ok(bts) = c.MarshalMsg(metaDataPoolGet()) {
            crc ^= xxhash_rust::xxh64::xxh64(&bts, 0);
            metaDataPoolPut(bts);
        }

        // Combine upper and lower part
        let tmp: [u8; 4] = ((crc ^ (crc >> 32)) as u32).to_le_bytes();
        tmp
    }
}

// XL metadata constants.
// XL meta version.
pub const xlMetaVersion101: &str = "1.0.1";

// XL meta version.
pub const xlMetaVersion100: &str = "1.0.0";

// XL meta format string.
pub const xlMetaFormat: &str = "xl";
