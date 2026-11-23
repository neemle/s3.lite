//! Healing tracker of a replaced drive: the persisted heal progress that `StorageAPI::Healing` returns. The struct
//! and its pure accessors live in the ports crate because the `StorageAPI` port names it (and it holds an
//! `Arc<dyn StorageAPI>`); the parts that publish to the process-wide heal state (`update`, `save`) stay in the root
//! crate as the extension trait `healingTrackerPersist`.
#![warn(unused_must_use)]
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::cmd::object_api_interface::get_object;
use crate::ports::object::ObjectLayer;
use crate::ports::storage::StorageAPI;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_types::cmd::{BucketInfo, DeleteOptions, HTTPRangeSpecMethods};
use s3lite_types::prelude::Result;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::admin_types;
use crate::s3_client::pkg::set;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;

pub const HEALING_TRACKER_FILENAME: &str = ".healing.bin";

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

// loadHealingTracker will load the healing tracker from the supplied disk.
// The disk ID will be validated against the loaded one.
pub async fn load_healing_tracker(ctx: &Ctx, disk: Option<Arc<dyn StorageAPI>>, sys_dirs: &SysDirs) -> Result<HealingTracker> {
    let Some(disk) = disk else { return Err(anyhow!("loadHealingTracker: nil drive given")) };
    let disk_id = disk.get_disk_id()?;
    let contents = disk.read_all(ctx, sys_dirs.meta().to_string(),
        path_join(&[BUCKET_META_PREFIX, HEALING_TRACKER_FILENAME])).await?;
    let mut tracker = HealingTracker::default();
    tracker.unmarshal_msg(&contents)?;
    if tracker.id != disk_id && tracker.id != "" {
        return Err(anyhow!("loadHealingTracker: drive id mismatch expected {}, got {}", tracker.id, disk_id));
    }
    tracker.disk = Some(disk);
    tracker.sys = Some(sys_dirs.clone());
    tracker.id = disk_id;
    tracker.mu = Arc::new(parking_lot::RwLock::new(()));
    Ok(tracker)
}

// newHealingTracker will create a new healing tracker for the disk.
pub fn new_healing_tracker() -> HealingTracker {
    HealingTracker {
        mu: Arc::new(parking_lot::RwLock::new(())),
        ..Default::default()
    }
}

pub fn init_healing_tracker(disk: Arc<dyn StorageAPI>, heal_id: &str, sys_dirs: &SysDirs) -> HealingTracker {
    let mut tracker = new_healing_tracker();
    tracker.sys = Some(sys_dirs.clone());
    let disk_id = disk.get_disk_id().unwrap_or_default();
    tracker.disk = Some(disk.clone());
    tracker.id = disk_id;
    tracker.heal_id = heal_id.to_string();
    tracker.path = disk.string();
    tracker.endpoint = disk.endpoint().string();
    tracker.started = Timestamp::now();
    let (pool_idx, set_idx, disk_idx) = disk.get_disk_loc();
    (tracker.pool_index, tracker.set_index, tracker.disk_index) = (pool_idx as i64, set_idx as i64, disk_idx as i64);
    tracker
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
        self.resume_bytes_done = 0;
        self.resume_bytes_failed = 0;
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
    pub fn update_prepare(&mut self) {
        let mu = self.mu.clone();
        let _g = mu.write();
        if self.id == "" || self.pool_index < 0 || self.set_index < 0 || self.disk_index < 0 {
            let disk = self.attached_disk();
            let id = disk.get_disk_id().unwrap_or_default();
            let (pool_idx, set_idx, disk_idx) = disk.get_disk_loc();
            self.id = id;
            (self.pool_index, self.set_index, self.disk_index) = (pool_idx as i64, set_idx as i64, disk_idx as i64);
        }
    }


    // The drive of the tracker (set by `initHealingTracker` / `loadHealingTracker`). A tracker built by hand without a
    // drive is a contract violation of the caller and panics here.
    fn attached_disk(&self) -> &Arc<dyn StorageAPI> {
        self.disk.as_ref().expect("healing tracker without a drive")
    }

    // The system directory of the drive (set by `initHealingTracker` / `loadHealingTracker`, like `disk`).
    pub fn sys_dirs(&self) -> &SysDirs {
        self.sys.as_ref().expect("healing tracker without a system directory")
    }

    // delete the tracker on disk.
    pub async fn delete(&self, ctx: &Ctx) -> Result<()> {
        self.attached_disk().delete(ctx, self.sys_dirs().meta().to_string(),
            path_join(&[BUCKET_META_PREFIX, HEALING_TRACKER_FILENAME]),
            DeleteOptions {
                recursive: false,
                immediate: false,
                ..Default::default()
            },
        ).await
    }

    pub fn is_healed(&self, bucket: &str) -> bool {
        let _g = self.mu.read();
        self.healed_buckets.iter().any(|healed| healed == bucket)
    }

    // resume will reset progress to the numbers at the start of the bucket.
    pub fn resume(&mut self) {
        let mu = self.mu.clone();
        let _g = mu.write();

        self.items_healed = self.resume_items_healed;
        self.items_failed = self.resume_items_failed;
        self.items_skipped = self.resume_items_skipped;
        self.bytes_done = self.resume_bytes_done;
        self.bytes_failed = self.resume_bytes_failed;
        self.bytes_skipped = self.resume_bytes_skipped;
    }

    // bucketDone should be called when a bucket is done healing.
    // Adds the bucket to the list of healed buckets and updates resume numbers.
    pub fn bucket_done(&mut self, bucket: &str) {
        let mu = self.mu.clone();
        let _g = mu.write();

        self.resume_items_healed = self.items_healed;
        self.resume_items_failed = self.items_failed;
        self.resume_items_skipped = self.items_skipped;
        self.resume_bytes_done = self.bytes_done;
        self.resume_bytes_failed = self.bytes_failed;
        self.resume_bytes_skipped = self.bytes_skipped;
        self.healed_buckets.push(bucket.to_string());
        // Delete...
        self.queued_buckets.retain(|queued| queued != bucket);
    }

    // setQueuedBuckets will add buckets, but exclude any that is already in h.HealedBuckets.
    // Order is preserved.
    pub fn set_queued_buckets(&mut self, buckets: &[BucketInfo]) {
        let mu = self.mu.clone();
        let _g = mu.write();

        let healed_set = set::create_string_set(&self.healed_buckets);
        self.queued_buckets = Vec::with_capacity(buckets.len());
        for bucket in buckets.iter() {
            if !healed_set.includes(&bucket.name) {
                self.queued_buckets.push(bucket.name.clone());
            }
        }
    }

    pub fn print_to(&self, writer: &mut dyn std::io::Write) {
        let _g = self.mu.read();

        // a tracker of strings, numbers and times always serializes
        let bytes = serde_json::to_vec_pretty(self).unwrap_or_default();
        let _ = writer.write_all(&bytes); // Go ignores the returned error
    }

    // toHealingDisk converts the information to admin_types.HealingDisk
    pub fn to_healing_disk(&self) -> admin_types::HealingDisk {
        let _g = self.mu.read();

        admin_types::HealingDisk {
            id: self.id.clone(),
            heal_id: self.heal_id.clone(),
            endpoint: self.endpoint.clone(),
            pool_index: self.pool_index,
            set_index: self.set_index,
            disk_index: self.disk_index,
            finished: self.finished,
            path: self.path.clone(),
            started: self.started,
            last_update: self.last_update,
            objects_total_count: self.objects_total_count,
            objects_total_size: self.objects_total_size,
            items_healed: self.items_healed,
            items_skipped: self.items_skipped,
            items_failed: self.items_failed,
            bytes_done: self.bytes_done,
            bytes_skipped: self.bytes_skipped,
            bytes_failed: self.bytes_failed,
            bucket: self.bucket.clone(),
            object: self.object.clone(),
            queued_buckets: self.queued_buckets.clone(),
            healed_buckets: self.healed_buckets.clone(),
            retry_attempts: self.retry_attempts,

            objects_healed: self.items_healed, // Deprecated July 2021
            objects_failed: self.items_failed, // Deprecated July 2021
            ..Default::default()
        }
    }
}
