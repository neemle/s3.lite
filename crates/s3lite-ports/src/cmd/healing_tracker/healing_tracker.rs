use s3lite_time::Timestamp;
use crate::ports::storage::StorageAPI;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;

// healingTracker is used to persist healing information during a heal.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename = "healingTracker")]
pub struct HealingTracker {
    #[serde(skip)]
    pub disk: Option<Arc<dyn StorageAPI>>,
    #[serde(skip)]
    pub mu: Arc<parking_lot::RwLock<()>>,
    // The system directory the tracker file lives in; set by `initHealingTracker` / `loadHealingTracker`.
    #[serde(skip)]
    pub sys: Option<SysDirs>,

    #[serde(rename = "ID")]
    pub id: String,
    #[serde(rename = "PoolIndex")]
    pub pool_index: i64,
    #[serde(rename = "SetIndex")]
    pub set_index: i64,
    #[serde(rename = "DiskIndex")]
    pub disk_index: i64,
    #[serde(rename = "Path")]
    pub path: String,
    #[serde(rename = "Endpoint")]
    pub endpoint: String,
    #[serde(rename = "Started")]
    pub started: Timestamp,
    #[serde(rename = "LastUpdate")]
    pub last_update: Timestamp,

    #[serde(rename = "ObjectsTotalCount")]
    pub objects_total_count: u64,
    #[serde(rename = "ObjectsTotalSize")]
    pub objects_total_size: u64,

    #[serde(rename = "ItemsHealed")]
    pub items_healed: u64,
    #[serde(rename = "ItemsFailed")]
    pub items_failed: u64,

    #[serde(rename = "BytesDone")]
    pub bytes_done: u64,
    #[serde(rename = "BytesFailed")]
    pub bytes_failed: u64,

    // Last object scanned.
    // TODO(port): `json:"-"` (still stored in msgp); serde cannot skip for JSON only
    #[serde(rename = "Bucket")]
    pub bucket: String,
    #[serde(rename = "Object")]
    pub object: String,

    // Numbers when current bucket started healing,
    // for resuming with correct numbers.
    // TODO(port): `json:"-"` (still stored in msgp)
    #[serde(rename = "ResumeItemsHealed")]
    pub resume_items_healed: u64,
    #[serde(rename = "ResumeItemsFailed")]
    pub resume_items_failed: u64,
    #[serde(rename = "ResumeItemsSkipped")]
    pub resume_items_skipped: u64,
    #[serde(rename = "ResumeBytesDone")]
    pub resume_bytes_done: u64,
    #[serde(rename = "ResumeBytesFailed")]
    pub resume_bytes_failed: u64,
    #[serde(rename = "ResumeBytesSkipped")]
    pub resume_bytes_skipped: u64,

    // Filled on startup/restarts.
    #[serde(rename = "QueuedBuckets")]
    pub queued_buckets: Vec<String>,

    // Filled during heal.
    #[serde(rename = "HealedBuckets")]
    pub healed_buckets: Vec<String>,

    // ID of the current healing operation
    #[serde(rename = "HealID")]
    pub heal_id: String,

    #[serde(rename = "ItemsSkipped")]
    pub items_skipped: u64,
    #[serde(rename = "BytesSkipped")]
    pub bytes_skipped: u64,

    #[serde(rename = "RetryAttempts")]
    pub retry_attempts: u64,

    #[serde(rename = "Finished")]
    pub finished: bool, // finished healing, whether with errors or not

    // Add future tracking capabilities
    // Be sure that they are included in toHealingDisk
}

impl HealingTracker {
    pub fn reset_healing(&mut self) {
        let mu = self.mu.clone();
        let _g = mu.write();

        self.items_healed = 0;
        self.items_failed = 0;
        self.bytes_done = 0;
        self.bytes_failed = 0;
        self.resume_items_healed = 0;
        self.resume_items_failed = 0;
        self.resume_items_skipped = 0;
        self.resume_bytes_done = 0;
        self.resume_bytes_failed = 0;
        self.resume_bytes_skipped = 0;
        self.items_skipped = 0;
        self.bytes_skipped = 0;

        self.healed_buckets = Vec::new();
        self.object = String::new();
        self.bucket = String::new();
    }

    pub fn get_last_update(&self) -> Timestamp {
        let _g = self.mu.read();

        self.last_update
    }

    pub fn get_bucket(&self) -> String {
        let _g = self.mu.read();

        self.bucket.clone()
    }

    pub fn set_bucket(&mut self, bucket: &str) {
        let mu = self.mu.clone();
        let _g = mu.write();

        self.bucket = bucket.to_string();
    }

    pub fn get_object(&self) -> String {
        let _g = self.mu.read();

        self.object.clone()
    }

    pub fn set_object(&mut self, object: &str) {
        let mu = self.mu.clone();
        let _g = mu.write();

        self.object = object.to_string();
    }

    pub fn update_progress(&mut self, success: bool, skipped: bool, bytes: u64) {
        let mu = self.mu.clone();
        let _g = mu.write();

        if success {
            self.items_healed += 1;
            self.bytes_done += bytes;
        } else if skipped {
            self.items_skipped += 1;
            self.bytes_skipped += bytes;
        } else {
            self.items_failed += 1;
            self.bytes_failed += bytes;
        }
    }

    // first (synchronous) half of update: fills in the tracker identity/location when missing.
}
