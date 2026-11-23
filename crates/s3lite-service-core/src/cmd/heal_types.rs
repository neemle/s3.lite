//! The vocabulary of the heal context that the rest of the core and the crates below the heal crate share.
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use s3lite_admin_types as admin_types;

/// PartialOperation is a successful upload/delete of an object
/// but not written in all disks (having quorum)
// msgp codegen (mrf_gen.go) replaced by serde derive.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PartialOperation {
    #[serde(rename = "Bucket")]
    pub bucket: String,
    #[serde(rename = "Object")]
    pub object: String,
    #[serde(rename = "VersionID")]
    pub version_id: String,
    // TODO(port): msgp `bin` encoding of []byte (needs serde_bytes)
    #[serde(rename = "Versions")]
    pub versions: Vec<u8>,
    #[serde(rename = "SetIndex")]
    pub set_index: isize,
    #[serde(rename = "PoolIndex")]
    pub pool_index: isize,
    #[serde(rename = "Queued")]
    pub queued: Timestamp,
    #[serde(rename = "BitrotScan")]
    pub bitrot_scan: bool,
}

/// What the metrics collectors read of the always present background heal sequence (the heal crate implements it over its
/// sequence; the slot stays empty while no background heal runs).
pub trait BackgroundHealView: Send + Sync {
    /// Whether the background sequence exists.
    fn is_running(&self) -> bool;
    fn last_heal_activity(&self) -> Option<Timestamp>;
    fn scanned_items(&self) -> HashMap<admin_types::HealItemType, i64>;
    fn healed_items(&self) -> HashMap<admin_types::HealItemType, i64>;
    fn failed_items(&self) -> HashMap<admin_types::HealItemType, i64>;
}
