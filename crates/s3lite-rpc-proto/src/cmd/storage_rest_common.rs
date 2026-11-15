//! PORT OF go-src/cmd/storage-rest-common.go (85 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use const_format::concatcp;
use s3lite_types::reloc::usage_cache::{dataUsageCache, dataUsageEntry};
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

/// nsScannerOptions: request of the NSScanner stream (map of 3: `id`, `m`, `c`; `c` is the nested `dataUsageCache`).
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct nsScannerOptions {
    #[serde(rename = "id")]
    pub DiskID: String,
    #[serde(rename = "m")]
    pub ScanMode: isize,
    #[serde(rename = "c")]
    pub Cache: Option<Box<dataUsageCache>>,
}

/// nsScannerResp: one message of the NSScanner response stream (map of 2: `u` = `dataUsageEntry`, `f` = `dataUsageCache`).
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct nsScannerResp {
    #[serde(rename = "u")]
    pub Update: Option<Box<dataUsageEntry>>,
    #[serde(rename = "f")]
    pub Final: Option<Box<dataUsageCache>>,
}
