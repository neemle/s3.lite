//! Healing tracker of a replaced drive: the persisted heal progress that `StorageAPI::Healing` returns. The struct
//! and its pure accessors live in the ports crate because the `StorageAPI` port names it (and it holds an
//! `Arc<dyn StorageAPI>`); the parts that publish to the process-wide heal state (`update`, `save`) stay in the root
//! crate as the extension trait `healingTrackerPersist`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use crate::madmin;
use crate::s3_client::pkg::set;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;

pub const healingTrackerFilename: &str = ".healing.bin";

// healingTracker is used to persist healing information during a heal.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct healingTracker {
    #[serde(skip)]
    pub disk: Option<Arc<dyn StorageAPI>>,
    #[serde(skip)]
    pub mu: Arc<parking_lot::RwLock<()>>,
    // The system directory the tracker file lives in; set by `initHealingTracker` / `loadHealingTracker`.
    #[serde(skip)]
    pub sys: Option<SysDirs>,

    pub ID: String,
    pub PoolIndex: i64,
    pub SetIndex: i64,
    pub DiskIndex: i64,
    pub Path: String,
    pub Endpoint: String,
    pub Started: Timestamp,
    pub LastUpdate: Timestamp,

    pub ObjectsTotalCount: u64,
    pub ObjectsTotalSize: u64,

    pub ItemsHealed: u64,
    pub ItemsFailed: u64,

    pub BytesDone: u64,
    pub BytesFailed: u64,

    // Last object scanned.
    // TODO(port): `json:"-"` (still stored in msgp); serde cannot skip for JSON only
    pub Bucket: String,
    pub Object: String,

    // Numbers when current bucket started healing,
    // for resuming with correct numbers.
    // TODO(port): `json:"-"` (still stored in msgp)
    pub ResumeItemsHealed: u64,
    pub ResumeItemsFailed: u64,
    pub ResumeItemsSkipped: u64,
    pub ResumeBytesDone: u64,
    pub ResumeBytesFailed: u64,
    pub ResumeBytesSkipped: u64,

    // Filled on startup/restarts.
    pub QueuedBuckets: Vec<String>,

    // Filled during heal.
    pub HealedBuckets: Vec<String>,

    // ID of the current healing operation
    pub HealID: String,

    pub ItemsSkipped: u64,
    pub BytesSkipped: u64,

    pub RetryAttempts: u64,

    pub Finished: bool, // finished healing, whether with errors or not

    // Add future tracking capabilities
    // Be sure that they are included in toHealingDisk
}

// loadHealingTracker will load the healing tracker from the supplied disk.
// The disk ID will be validated against the loaded one.
pub async fn loadHealingTracker(ctx: &Ctx, disk: Option<Arc<dyn StorageAPI>>, sys: &SysDirs) -> Result<healingTracker> {
    if disk.is_none() {
        return Err(anyhow!("loadHealingTracker: nil drive given"));
    }
    let disk = disk.unwrap();
    let diskID = disk.GetDiskID()?;
    let b = disk.ReadAll(ctx, sys.meta().to_string(),
        pathJoin(&[bucketMetaPrefix, healingTrackerFilename])).await?;
    let mut h = healingTracker::default();
    h.UnmarshalMsg(&b)?;
    if h.ID != diskID && h.ID != "" {
        return Err(anyhow!("loadHealingTracker: drive id mismatch expected {}, got {}", h.ID, diskID));
    }
    h.disk = Some(disk);
    h.sys = Some(sys.clone());
    h.ID = diskID;
    h.mu = Arc::new(parking_lot::RwLock::new(()));
    Ok(h)
}

// newHealingTracker will create a new healing tracker for the disk.
pub fn newHealingTracker() -> healingTracker {
    healingTracker {
        mu: Arc::new(parking_lot::RwLock::new(())),
        ..Default::default()
    }
}

pub fn initHealingTracker(disk: Arc<dyn StorageAPI>, healID: &str, sys: &SysDirs) -> healingTracker {
    let mut h = newHealingTracker();
    h.sys = Some(sys.clone());
    let diskID = disk.GetDiskID().unwrap_or_default();
    h.disk = Some(disk.clone());
    h.ID = diskID;
    h.HealID = healID.to_string();
    h.Path = disk.String();
    h.Endpoint = disk.Endpoint().String();
    h.Started = Timestamp::now();
    let (poolIdx, setIdx, diskIdx) = disk.GetDiskLoc();
    (h.PoolIndex, h.SetIndex, h.DiskIndex) = (poolIdx as i64, setIdx as i64, diskIdx as i64);
    h
}

impl healingTracker {
    pub fn resetHealing(&mut self) {
        let mu = self.mu.clone();
        let _g = mu.write();

        self.ItemsHealed = 0;
        self.ItemsFailed = 0;
        self.BytesDone = 0;
        self.BytesFailed = 0;
        self.ResumeItemsHealed = 0;
        self.ResumeItemsFailed = 0;
        self.ResumeBytesDone = 0;
        self.ResumeBytesFailed = 0;
        self.ItemsSkipped = 0;
        self.BytesSkipped = 0;

        self.HealedBuckets = Vec::new();
        self.Object = String::new();
        self.Bucket = String::new();
    }

    pub fn getLastUpdate(&self) -> Timestamp {
        let _g = self.mu.read();

        self.LastUpdate
    }

    pub fn getBucket(&self) -> String {
        let _g = self.mu.read();

        self.Bucket.clone()
    }

    pub fn setBucket(&mut self, bucket: &str) {
        let mu = self.mu.clone();
        let _g = mu.write();

        self.Bucket = bucket.to_string();
    }

    pub fn getObject(&self) -> String {
        let _g = self.mu.read();

        self.Object.clone()
    }

    pub fn setObject(&mut self, object: &str) {
        let mu = self.mu.clone();
        let _g = mu.write();

        self.Object = object.to_string();
    }

    pub fn updateProgress(&mut self, success: bool, skipped: bool, bytes: u64) {
        let mu = self.mu.clone();
        let _g = mu.write();

        if success {
            self.ItemsHealed += 1;
            self.BytesDone += bytes;
        } else if skipped {
            self.ItemsSkipped += 1;
            self.BytesSkipped += bytes;
        } else {
            self.ItemsFailed += 1;
            self.BytesFailed += bytes;
        }
    }

    // first (synchronous) half of update: fills in the tracker identity/location when missing.
    pub fn update_prepare(&mut self) {
        let mu = self.mu.clone();
        let _g = mu.write();
        if self.ID == "" || self.PoolIndex < 0 || self.SetIndex < 0 || self.DiskIndex < 0 {
            self.ID = self.disk.as_ref().unwrap().GetDiskID().unwrap_or_default();
            let (poolIdx, setIdx, diskIdx) = self.disk.as_ref().unwrap().GetDiskLoc();
            (self.PoolIndex, self.SetIndex, self.DiskIndex) = (poolIdx as i64, setIdx as i64, diskIdx as i64);
        }
    }


    // The system directory of the drive (set by `initHealingTracker` / `loadHealingTracker`, like `disk`).
    pub fn sys_dirs(&self) -> &SysDirs {
        self.sys.as_ref().expect("healing tracker without a system directory")
    }

    // delete the tracker on disk.
    pub async fn delete(&self, ctx: &Ctx) -> Result<()> {
        self.disk.as_ref().unwrap().Delete(ctx, self.sys_dirs().meta().to_string(),
            pathJoin(&[bucketMetaPrefix, healingTrackerFilename]),
            DeleteOptions {
                Recursive: false,
                Immediate: false,
                ..Default::default()
            },
        ).await
    }

    pub fn isHealed(&self, bucket: &str) -> bool {
        let _g = self.mu.read();
        self.HealedBuckets.iter().any(|b| b == bucket)
    }

    // resume will reset progress to the numbers at the start of the bucket.
    pub fn resume(&mut self) {
        let mu = self.mu.clone();
        let _g = mu.write();

        self.ItemsHealed = self.ResumeItemsHealed;
        self.ItemsFailed = self.ResumeItemsFailed;
        self.ItemsSkipped = self.ResumeItemsSkipped;
        self.BytesDone = self.ResumeBytesDone;
        self.BytesFailed = self.ResumeBytesFailed;
        self.BytesSkipped = self.ResumeBytesSkipped;
    }

    // bucketDone should be called when a bucket is done healing.
    // Adds the bucket to the list of healed buckets and updates resume numbers.
    pub fn bucketDone(&mut self, bucket: &str) {
        let mu = self.mu.clone();
        let _g = mu.write();

        self.ResumeItemsHealed = self.ItemsHealed;
        self.ResumeItemsFailed = self.ItemsFailed;
        self.ResumeItemsSkipped = self.ItemsSkipped;
        self.ResumeBytesDone = self.BytesDone;
        self.ResumeBytesFailed = self.BytesFailed;
        self.ResumeBytesSkipped = self.BytesSkipped;
        self.HealedBuckets.push(bucket.to_string());
        // Delete...
        self.QueuedBuckets.retain(|b| b != bucket);
    }

    // setQueuedBuckets will add buckets, but exclude any that is already in h.HealedBuckets.
    // Order is preserved.
    pub fn setQueuedBuckets(&mut self, buckets: &[BucketInfo]) {
        let mu = self.mu.clone();
        let _g = mu.write();

        let s = set::CreateStringSet(&self.HealedBuckets);
        self.QueuedBuckets = Vec::with_capacity(buckets.len());
        for b in buckets.iter() {
            if !s.Contains(&b.Name) {
                self.QueuedBuckets.push(b.Name.clone());
            }
        }
    }

    pub fn printTo(&self, writer: &mut dyn std::io::Write) {
        let _g = self.mu.read();

        let b = match serde_json::to_vec_pretty(self) {
            Ok(b) => b,
            Err(err) => {
                let _ = writer.write_all(err.to_string().as_bytes()); // Go ignores the returned error
                return;
            }
        };
        let _ = writer.write_all(&b); // Go ignores the returned error
    }

    // toHealingDisk converts the information to madmin.HealingDisk
    pub fn toHealingDisk(&self) -> madmin::HealingDisk {
        let _g = self.mu.read();

        madmin::HealingDisk {
            ID: self.ID.clone(),
            HealID: self.HealID.clone(),
            Endpoint: self.Endpoint.clone(),
            PoolIndex: self.PoolIndex,
            SetIndex: self.SetIndex,
            DiskIndex: self.DiskIndex,
            Finished: self.Finished,
            Path: self.Path.clone(),
            Started: self.Started,
            LastUpdate: self.LastUpdate,
            ObjectsTotalCount: self.ObjectsTotalCount,
            ObjectsTotalSize: self.ObjectsTotalSize,
            ItemsHealed: self.ItemsHealed,
            ItemsSkipped: self.ItemsSkipped,
            ItemsFailed: self.ItemsFailed,
            BytesDone: self.BytesDone,
            BytesSkipped: self.BytesSkipped,
            BytesFailed: self.BytesFailed,
            Bucket: self.Bucket.clone(),
            Object: self.Object.clone(),
            QueuedBuckets: self.QueuedBuckets.clone(),
            HealedBuckets: self.HealedBuckets.clone(),
            RetryAttempts: self.RetryAttempts,

            ObjectsHealed: self.ItemsHealed, // Deprecated July 2021
            ObjectsFailed: self.ItemsFailed, // Deprecated July 2021
            ..Default::default()
        }
    }
}
