//! PORT OF go-src/cmd/storage-rest-common.go (85 lines)
#![warn(unused_must_use)]
use s3lite_kernel::domain::kernel::vendor_ident::Ident;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;

use const_format::concatcp;
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageEntry};
use serde::{Deserialize, Serialize};

//go:generate msgp -file $GOFILE -unexported

pub const STORAGE_REST_VERSION: &str = "v63"; // Introduce RenamePart and ReadParts API
pub const STORAGE_REST_VERSION_PREFIX: &str = concatcp!(SLASH_SEPARATOR, STORAGE_REST_VERSION);
/// `/{vendor}/storage`, below the reserved bucket path.
pub static STORAGE_REST_PREFIX: Ident = Ident::path("/storage");

pub const STORAGE_REST_METHOD_HEALTH: &str = "/health";

pub const STORAGE_REST_METHOD_APPEND_FILE: &str = "/afile";
pub const STORAGE_REST_METHOD_CREATE_FILE: &str = "/cfile";
pub const STORAGE_REST_METHOD_WRITE_ALL: &str = "/wall";
pub const STORAGE_REST_METHOD_READ_VERSION: &str = "/rver";
pub const STORAGE_REST_METHOD_READ_XL: &str = "/rxl";
pub const STORAGE_REST_METHOD_READ_ALL: &str = "/rall";
pub const STORAGE_REST_METHOD_READ_FILE: &str = "/rfile";
pub const STORAGE_REST_METHOD_READ_FILE_STREAM: &str = "/rfilest";
pub const STORAGE_REST_METHOD_LIST_DIR: &str = "/ls";
pub const STORAGE_REST_METHOD_DELETE_VERSIONS: &str = "/dvers";
pub const STORAGE_REST_METHOD_RENAME_FILE: &str = "/rfile";
pub const STORAGE_REST_METHOD_VERIFY_FILE: &str = "/vfile";
pub const STORAGE_REST_METHOD_STAT_INFO_FILE: &str = "/sfile";
pub const STORAGE_REST_METHOD_CLEAN_ABANDONED: &str = "/cln";
pub const STORAGE_REST_METHOD_DELETE_BULK: &str = "/dblk";
pub const STORAGE_REST_METHOD_READ_PARTS: &str = "/rps";

pub const STORAGE_REST_VOLUME: &str = "vol";
pub const STORAGE_REST_VOLUMES: &str = "vols";
pub const STORAGE_REST_DIR_PATH: &str = "dpath";
pub const STORAGE_REST_FILE_PATH: &str = "fp";
pub const STORAGE_REST_VERSION_ID: &str = "vid";
pub const STORAGE_REST_HEALING: &str = "heal";
pub const STORAGE_REST_TOTAL_VERSIONS: &str = "tvers";
pub const STORAGE_REST_SRC_VOLUME: &str = "svol";
pub const STORAGE_REST_SRC_PATH: &str = "spath";
pub const STORAGE_REST_DST_VOLUME: &str = "dvol";
pub const STORAGE_REST_DST_PATH: &str = "dpath";
pub const STORAGE_REST_OFFSET: &str = "offset";
pub const STORAGE_REST_LENGTH: &str = "length";
pub const STORAGE_REST_COUNT: &str = "count";
pub const STORAGE_REST_BITROT_ALGO: &str = "balg";
pub const STORAGE_REST_BITROT_HASH: &str = "bhash";
pub const STORAGE_REST_DISK_ID: &str = "did";
pub const STORAGE_REST_FORCE_DELETE: &str = "fdel";
pub const STORAGE_REST_GLOB: &str = "glob";
pub const STORAGE_REST_METRICS: &str = "metrics";
pub const STORAGE_REST_DRIVE_QUORUM: &str = "dquorum";
pub const STORAGE_REST_ORIG_VOLUME: &str = "ovol";
pub const STORAGE_REST_INCL_FREE_VERSIONS: &str = "incl-fv";
pub const STORAGE_REST_RANGE: &str = "rng";

/// nsScannerOptions: request of the NSScanner stream (map of 3: `id`, `m`, `c`; `c` is the nested `dataUsageCache`).
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename = "nsScannerOptions")]
pub struct NsScannerOptions {
    #[serde(rename = "id")]
    pub disk_id: String,
    #[serde(rename = "m")]
    pub scan_mode: isize,
    #[serde(rename = "c")]
    pub cache: Option<Box<DataUsageCache>>,
}

/// nsScannerResp: one message of the NSScanner response stream (map of 2: `u` = `dataUsageEntry`, `f` = `dataUsageCache`).
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename = "nsScannerResp")]
pub struct NsScannerResp {
    #[serde(rename = "u")]
    pub update: Option<Box<DataUsageEntry>>,
    #[serde(rename = "f")]
    pub final_: Option<Box<DataUsageCache>>,
}

#[cfg(test)]
#[path = "storage_rest_common_tests.rs"]
mod storage_rest_common_tests;
