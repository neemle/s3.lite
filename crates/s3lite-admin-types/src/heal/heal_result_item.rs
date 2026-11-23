use crate::heal::zero_usize::is_zero_usize;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::Disk;
use crate::heal::constants::{DRIVE_STATE_CORRUPT, DRIVE_STATE_MISSING};
use crate::heal::heal_item_type::HealItemType;
use crate::heal::heal_result_drives::HealResultDrives;
use crate::heal::zero_usize::count_state;

// HealResultItem - struct for an individual heal result item
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HealResultItem {
    #[serde(rename = "resultId", default)]
    pub result_index: i64,
    #[serde(rename = "type", default)]
    pub type_: HealItemType,
    #[serde(rename = "bucket", default)]
    pub bucket: String,
    #[serde(rename = "object", default)]
    pub object: String,
    #[serde(rename = "versionId", default)]
    pub version_id: String,
    #[serde(rename = "detail", default)]
    pub detail: String,
    #[serde(rename = "parityBlocks", default, skip_serializing_if = "is_zero_usize")]
    pub parity_blocks: usize,
    #[serde(rename = "dataBlocks", default, skip_serializing_if = "is_zero_usize")]
    pub data_blocks: usize,
    #[serde(rename = "diskCount", default)]
    pub disk_count: usize,
    #[serde(rename = "setCount", default)]
    pub set_count: isize, // Go int; -1 is the invalid sentinel for bucket heal
    // below slices are from drive info.
    #[serde(rename = "Before", default)]
    pub before: HealResultDrives,
    #[serde(rename = "After", default)]
    pub after: HealResultDrives,
    #[serde(rename = "objectSize", default)]
    pub object_size: i64,
}

impl HealResultItem {
// GetMissingCounts - returns the number of missing disks before
    // and after heal
    pub fn get_missing_counts(&self) -> (i32, i32) {
        (count_state(&self.before.drives, DRIVE_STATE_MISSING), count_state(&self.after.drives, DRIVE_STATE_MISSING))
    }

// GetCorruptedCounts - returns the number of corrupted disks before
    // and after heal
    pub fn get_corrupted_counts(&self) -> (i32, i32) {
        (count_state(&self.before.drives, DRIVE_STATE_CORRUPT), count_state(&self.after.drives, DRIVE_STATE_CORRUPT))
    }
}
