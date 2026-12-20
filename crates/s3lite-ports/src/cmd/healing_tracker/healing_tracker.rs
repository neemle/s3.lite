use s3lite_time::Timestamp;
use s3lite_stored_model::{HealProgress, HealRecordError, StoredInstant};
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

impl HealingTracker {
    /// The figures of the tracker as a record keeps them. The lock of the tracker is not taken: the caller holds it.
    pub fn progress(&self) -> HealProgress {
        let instant = |time: Timestamp| StoredInstant { seconds: time.0.timestamp(), nanos: time.0.timestamp_subsec_nanos() };
        HealProgress {
            drive_id: self.id.clone(),
            pool_index: self.pool_index,
            set_index: self.set_index,
            drive_index: self.disk_index,
            path: self.path.clone(),
            endpoint: self.endpoint.clone(),
            started: instant(self.started),
            last_update: instant(self.last_update),
            bucket: self.bucket.clone(),
            object: self.object.clone(),
            queued_buckets: self.queued_buckets.clone(),
            healed_buckets: self.healed_buckets.clone(),
            heal_id: self.heal_id.clone(),
            finished: self.finished,
            ..self.counters()
        }
    }

    /// The members of the record that are numbers of things done, the rest left empty.
    fn counters(&self) -> HealProgress {
        HealProgress {
            objects_total_count: self.objects_total_count,
            objects_total_size: self.objects_total_size,
            items_healed: self.items_healed,
            items_failed: self.items_failed,
            items_skipped: self.items_skipped,
            bytes_done: self.bytes_done,
            bytes_failed: self.bytes_failed,
            bytes_skipped: self.bytes_skipped,
            resume_items_healed: self.resume_items_healed,
            resume_items_failed: self.resume_items_failed,
            resume_items_skipped: self.resume_items_skipped,
            resume_bytes_done: self.resume_bytes_done,
            resume_bytes_failed: self.resume_bytes_failed,
            resume_bytes_skipped: self.resume_bytes_skipped,
            retry_attempts: self.retry_attempts,
            ..HealProgress::default()
        }
    }

    /// Takes the figures of a record in. Nothing is taken when one of its times is not a time.
    pub fn restore_progress(&mut self, progress: HealProgress) -> Result<(), HealRecordError> {
        let time = |instant: StoredInstant| {
            Timestamp::from_unix(instant.seconds, instant.nanos).ok_or(HealRecordError::InvalidInstant(instant))
        };
        let started = time(progress.started)?;
        let last_update = time(progress.last_update)?;
        self.started = started;
        self.last_update = last_update;
        self.restore_counters(&progress);
        self.restore_names(progress);
        Ok(())
    }

    fn restore_counters(&mut self, progress: &HealProgress) {
        self.pool_index = progress.pool_index;
        self.set_index = progress.set_index;
        self.disk_index = progress.drive_index;
        self.objects_total_count = progress.objects_total_count;
        self.objects_total_size = progress.objects_total_size;
        self.items_healed = progress.items_healed;
        self.items_failed = progress.items_failed;
        self.items_skipped = progress.items_skipped;
        self.bytes_done = progress.bytes_done;
        self.bytes_failed = progress.bytes_failed;
        self.bytes_skipped = progress.bytes_skipped;
        self.resume_items_healed = progress.resume_items_healed;
        self.resume_items_failed = progress.resume_items_failed;
        self.resume_items_skipped = progress.resume_items_skipped;
        self.resume_bytes_done = progress.resume_bytes_done;
        self.resume_bytes_failed = progress.resume_bytes_failed;
        self.resume_bytes_skipped = progress.resume_bytes_skipped;
        self.retry_attempts = progress.retry_attempts;
        self.finished = progress.finished;
    }

    fn restore_names(&mut self, progress: HealProgress) {
        self.id = progress.drive_id;
        self.path = progress.path;
        self.endpoint = progress.endpoint;
        self.bucket = progress.bucket;
        self.object = progress.object;
        self.queued_buckets = progress.queued_buckets;
        self.healed_buckets = progress.healed_buckets;
        self.heal_id = progress.heal_id;
    }
}
