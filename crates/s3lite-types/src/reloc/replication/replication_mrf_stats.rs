use crate::reloc::replication::timed::*;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use std::sync::atomic::{AtomicU64, Ordering};
use parking_lot::Mutex;
use regex::Regex;
use s3lite_kernel::domain::kernel::units;
use s3lite_bucket_rules::domain::bucket_rules::replication;
use crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;

// ReplicationMRFStats holds stats of MRF backlog saved to disk in the last 5 minutes
// and number of entries that failed replication after 3 retries
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct ReplicationMRFStats {
    #[serde(rename = "failedCount_last5min")]
    pub last_failed_count: u64,
    // Count of unreplicated entries that were dropped after MRF retry limit reached since cluster start.
    #[serde(rename = "droppedCount_since_uptime")]
    pub total_dropped_count: u64,
    // Bytes of unreplicated entries that were dropped after MRF retry limit reached since cluster start.
    #[serde(rename = "droppedBytes_since_uptime")]
    pub total_dropped_bytes: u64,
}
