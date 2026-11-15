//! The part of `format.json` the drive itself interprets: its own disk ID (`xl.this`), the set layout (`xl.sets`, to
//! find
//! the drive's position) and the distribution algorithm (CRCMOD marks a legacy layout). The full format type, its
//! versions and their migration belong to the erasure layer; this struct reads the same JSON keys and ignores the rest.
//! Crate-private (the root crate keeps `formatErasureV3` for the rest of the server).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
#![warn(unused_must_use)]
use crate::prelude::*;
use s3lite_types::cmd::storage_errors::StorageError;

/// `formatErasureVersionV2DistributionAlgoV1`: the legacy distribution algorithm of format version 2.
pub(crate) const distributionAlgoCRCMOD: &str = "CRCMOD";

/// `offlineDiskUUID`: the ID that stands for an offline drive inside a set layout.
pub(crate) const offlineDiskUUID: &str = "ffffffff-ffff-ffff-ffff-ffffffffffff";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct diskFormatErasure {
    /// The drive's own ID.
    #[serde(rename = "this", default)]
    pub This: String,
    /// The drive IDs of every set, in layout order.
    #[serde(rename = "sets", default)]
    pub Sets: Vec<Vec<String>>,
    /// The distribution algorithm of the layout.
    #[serde(rename = "distributionAlgo", default)]
    pub DistributionAlgo: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct diskFormat {
    #[serde(rename = "xl", default)]
    pub Erasure: diskFormatErasure,
}

impl diskFormat {
    /// Whether the layout uses the legacy CRCMOD distribution.
    pub(crate) fn legacy(&self) -> bool {
        self.Erasure.DistributionAlgo == distributionAlgoCRCMOD
    }
}

/// findDiskIndex - returns the i,j'th position of `diskID` in the set layout: i is the set index, j the drive index in
/// the set (same answers as the erasure layer's `findDiskIndexByDiskID`).
pub(crate) fn diskFormatIndexOf(format: &diskFormat, diskID: &str) -> Result<(i32, i32)> {
    if diskID == "" {
        return Err(StorageError::DiskNotFound.into());
    }
    if diskID == offlineDiskUUID {
        return Err(anyhow!("DriveID: {} is offline", diskID));
    }
    for (i, set) in format.Erasure.Sets.iter().enumerate() {
        // The Go loop bounds every set by the length of the first one; sets of one layout have equal length.
        let width = format.Erasure.Sets[0].len().min(set.len());
        if let Some(j) = set[..width].iter().position(|id| id == diskID) {
            return Ok((i as i32, j as i32));
        }
    }
    Err(anyhow!("DriveID: {} not found", diskID))
}
