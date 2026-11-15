//! PORT OF go-src/cmd/storage-rest-common.go (85 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use const_format::concatcp;
use serde::{Deserialize, Serialize};

//go:generate msgp -file $GOFILE -unexported

pub const storageRESTVersion: &str = "v63"; // Introduce RenamePart and ReadParts API
pub const storageRESTVersionPrefix: &str = concatcp!(SlashSeparator, storageRESTVersion);
pub const storageRESTPrefix: &str = concatcp!(sysReservedBucketPath, "/storage");

pub const storageRESTMethodHealth: &str = "/health";

pub const storageRESTMethodAppendFile: &str = "/afile";
pub const storageRESTMethodCreateFile: &str = "/cfile";
pub const storageRESTMethodWriteAll: &str = "/wall";
pub const storageRESTMethodReadVersion: &str = "/rver";
pub const storageRESTMethodReadXL: &str = "/rxl";
pub const storageRESTMethodReadAll: &str = "/rall";
pub const storageRESTMethodReadFile: &str = "/rfile";
pub const storageRESTMethodReadFileStream: &str = "/rfilest";
pub const storageRESTMethodListDir: &str = "/ls";
pub const storageRESTMethodDeleteVersions: &str = "/dvers";
pub const storageRESTMethodRenameFile: &str = "/rfile";
pub const storageRESTMethodVerifyFile: &str = "/vfile";
pub const storageRESTMethodStatInfoFile: &str = "/sfile";
pub const storageRESTMethodCleanAbandoned: &str = "/cln";
pub const storageRESTMethodDeleteBulk: &str = "/dblk";
pub const storageRESTMethodReadParts: &str = "/rps";

pub const storageRESTVolume: &str = "vol";
pub const storageRESTVolumes: &str = "vols";
pub const storageRESTDirPath: &str = "dpath";
pub const storageRESTFilePath: &str = "fp";
pub const storageRESTVersionID: &str = "vid";
pub const storageRESTHealing: &str = "heal";
pub const storageRESTTotalVersions: &str = "tvers";
pub const storageRESTSrcVolume: &str = "svol";
pub const storageRESTSrcPath: &str = "spath";
pub const storageRESTDstVolume: &str = "dvol";
pub const storageRESTDstPath: &str = "dpath";
pub const storageRESTOffset: &str = "offset";
pub const storageRESTLength: &str = "length";
pub const storageRESTCount: &str = "count";
pub const storageRESTBitrotAlgo: &str = "balg";
pub const storageRESTBitrotHash: &str = "bhash";
pub const storageRESTDiskID: &str = "did";
pub const storageRESTForceDelete: &str = "fdel";
pub const storageRESTGlob: &str = "glob";
pub const storageRESTMetrics: &str = "metrics";
pub const storageRESTDriveQuorum: &str = "dquorum";
pub const storageRESTOrigVolume: &str = "ovol";
pub const storageRESTInclFreeVersions: &str = "incl-fv";
pub const storageRESTRange: &str = "rng";

/// Codec seam for the usage-cache payloads of the namespace scanner messages.
///
/// The nested `dataUsageCache` / `dataUsageEntry` values are msgp maps of the data-scanner vocabulary, which still lives
/// in the root crate (`cmd::data_usage_cache`, relocation step R12 of the split plan: it depends on `BucketInfo`,
/// `sizeSummary`, lifecycle types). This crate must not depend on the root, so the two messages below are generic over
/// the payload types and only need these two methods (the signatures of the Go msgp `Marshaler` / `Unmarshaler`). The
/// root instantiates the messages with its real types (`pub type nsScannerOptions = ...<dataUsageCache>` in
/// `cmd::storage_rest_common`), so the wire bytes are exactly those of the Go build. When the cache types move down,
/// this trait and the type parameters can be deleted.
pub trait UsageMsgp: Default + Clone {
    /// MarshalMsg appends the msgp encoding of `self` to `b`.
    fn MarshalMsg(&self, b: Vec<u8>) -> Result<Vec<u8>>;
    /// UnmarshalMsg decodes one value from the front of `bts` and returns the unread rest.
    fn UnmarshalMsg<'a>(&mut self, bts: &'a [u8]) -> Result<&'a [u8]>;
}

/// nsScannerOptions: request of the NSScanner stream (map of 3: `id`, `m`, `c`). `C` is `dataUsageCache`.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct nsScannerOptions<C> {
    #[serde(rename = "id")]
    pub DiskID: String,
    #[serde(rename = "m")]
    pub ScanMode: isize,
    #[serde(rename = "c")]
    pub Cache: Option<Box<C>>,
}

/// nsScannerResp: one message of the NSScanner response stream (map of 2: `u`, `f`). `E` is `dataUsageEntry`,
/// `C` is `dataUsageCache`.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct nsScannerResp<E, C> {
    #[serde(rename = "u")]
    pub Update: Option<Box<E>>,
    #[serde(rename = "f")]
    pub Final: Option<Box<C>>,
}
