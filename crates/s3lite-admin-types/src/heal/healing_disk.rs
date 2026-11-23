use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::info::Disk;

// HealingDisk contains information about a drive being healed
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HealingDisk {
    // Copied from cmd/background-newdisks-heal-ops.go
    // When adding new fields make sure to add them to healingTracker.toHealingDisk
    #[serde(rename = "id", default)]
    pub id: String,
    #[serde(rename = "heal_id", default)]
    pub heal_id: String,
    #[serde(rename = "pool_index", default)]
    pub pool_index: i64,
    #[serde(rename = "set_index", default)]
    pub set_index: i64,
    #[serde(rename = "disk_index", default)]
    pub disk_index: i64,
    #[serde(rename = "endpoint", default)]
    pub endpoint: String,
    #[serde(rename = "path", default)]
    pub path: String,
    #[serde(rename = "started", default, with = "s3lite_time::go_json")]
    pub started: Timestamp,
    #[serde(rename = "last_update", default, with = "s3lite_time::go_json")]
    pub last_update: Timestamp,
    #[serde(rename = "retry_attempts", default)]
    pub retry_attempts: u64,
    #[serde(rename = "objects_total_count", default)]
    pub objects_total_count: u64,
    #[serde(rename = "objects_total_size", default)]
    pub objects_total_size: u64,

    #[serde(rename = "items_healed", default)]
    pub items_healed: u64,
    #[serde(rename = "items_failed", default)]
    pub items_failed: u64,
    #[serde(rename = "items_skipped", default)]
    pub items_skipped: u64,
    #[serde(rename = "bytes_done", default)]
    pub bytes_done: u64,
    #[serde(rename = "bytes_failed", default)]
    pub bytes_failed: u64,
    #[serde(rename = "bytes_skipped", default)]
    pub bytes_skipped: u64,

    #[serde(rename = "objects_healed", default)]
    pub objects_healed: u64, // Deprecated July 2021
    #[serde(rename = "objects_failed", default)]
    pub objects_failed: u64, // Deprecated July 2021

    // Last object scanned.
    #[serde(rename = "current_bucket", default)]
    pub bucket: String,
    #[serde(rename = "current_object", default)]
    pub object: String,

    // Filled on startup/restarts.
    #[serde(rename = "queued_buckets", default)]
    pub queued_buckets: Vec<String>,
    // Filled during heal.
    #[serde(rename = "healed_buckets", default)]
    pub healed_buckets: Vec<String>,

    #[serde(rename = "finished", default)]
    pub finished: bool,
}
