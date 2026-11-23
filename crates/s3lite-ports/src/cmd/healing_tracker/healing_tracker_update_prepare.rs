use crate::cmd::healing_tracker::healing_tracker::HealingTracker;
use crate::ports::storage::StorageAPI;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_types::cmd::{BucketInfo, DeleteOptions};
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use crate::prelude::Result;
use std::sync::Arc;
use crate::admin_types;
use crate::s3_client::pkg::set;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use crate::cmd::healing_tracker::HEALING_TRACKER_FILENAME;

impl HealingTracker {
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
