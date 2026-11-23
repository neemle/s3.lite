//! The part of `format.json` the drive itself interprets: its own disk ID (`xl.this`), the set layout (`xl.sets`, to
//! find the drive's position) and the distribution algorithm (CRCMOD marks a legacy layout). The full format type,
//! its versions and their migration belong to the erasure layer; this struct reads the same JSON keys and ignores the
//! rest. Crate-private (the root crate keeps `formatErasureV3` for the rest of the server).
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_types::cmd::storage_errors::StorageError;

/// `formatErasureVersionV2DistributionAlgoV1`: the legacy distribution algorithm of format version 2.
pub(crate) const DISTRIBUTION_ALGO_CRCMOD: &str = "CRCMOD";

/// `offlineDiskUUID`: the ID that stands for an offline drive inside a set layout.
pub(crate) const OFFLINE_DISK_UUID: &str = "ffffffff-ffff-ffff-ffff-ffffffffffff";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "diskFormatErasure")]
pub(crate) struct DiskFormatErasure {
    /// The drive's own ID.
    #[serde(rename = "this", default)]
    pub this: String,
    /// The drive IDs of every set, in layout order.
    #[serde(rename = "sets", default)]
    pub sets: Vec<Vec<String>>,
    /// The distribution algorithm of the layout.
    #[serde(rename = "distributionAlgo", default)]
    pub distribution_algo: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "diskFormat")]
pub(crate) struct DiskFormat {
    #[serde(rename = "xl", default)]
    pub erasure: DiskFormatErasure,
}

impl DiskFormat {
    /// Whether the layout uses the legacy CRCMOD distribution.
    pub(crate) fn legacy(&self) -> bool {
        self.erasure.distribution_algo == DISTRIBUTION_ALGO_CRCMOD
    }
}

/// findDiskIndex - returns the i,j'th position of `diskID` in the set layout: i is the set index, j the drive index in
/// the set (same answers as the erasure layer's `findDiskIndexByDiskID`).
pub(crate) fn disk_format_index_of(format: &DiskFormat, disk_id: &str) -> Result<(i32, i32)> {
    if disk_id == "" {
        return Err(StorageError::DiskNotFound.into());
    }
    if disk_id == OFFLINE_DISK_UUID {
        return Err(anyhow!("DriveID: {disk_id} is offline"));
    }
    for (i, set) in format.erasure.sets.iter().enumerate() {
        // The Go loop bounds every set by the length of the first one; sets of one layout have equal length.
        let width = format.erasure.sets[0].len().min(set.len());
        if let Some(j) = set[..width].iter().position(|id| id == disk_id) {
            return Ok((i as i32, j as i32));
        }
    }
    Err(anyhow!("DriveID: {disk_id} not found"))
}
