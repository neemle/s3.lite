use crate::global_heal::ErasureObjectsGlobalHeal1;
use crate::cmd::{
    DATA_USAGE_CACHE_NAME, DataUsageCacheIO,
    DataUsageCacheUsage, ErasureServerPools, HealingTrackerPersist, SharedHealingTracker,
    bug_log_if, healing_log_event, healing_log_if,
};
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::storage::StorageAPI;
use std::sync::Arc;
use s3lite_types::reloc::misc::{BUCKET_META_PREFIX, SYS_CONFIG_PREFIX, must_get_uuid};
use s3lite_types::cmd::{
    BucketInfo, BucketOptions, Endpoint,
    StorageError,
};
use s3lite_types::reloc::usage_cache::{DATA_USAGE_ROOT, DataUsageCache};
use anyhow::{Result, anyhow};
use s3lite_ports::cmd::{HealingTracker, init_healing_tracker, load_healing_tracker};
use s3lite_v1_heal::V1HealRecords;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::units;
use crate::lowered::auto_heal::heal_spawn::error_chain_has;
use crate::lowered::auto_heal::auto_heal_error::AutoHealError;

#[cfg(test)]
#[path = "fresh_disk_healing_tests.rs"]
mod tests;

// The healing of one replaced drive, under the lock of its erasure set: the tracker on the drive records the progress.
pub struct FreshDiskHealing<'a> {
    pub ctx: &'a Ctx,
    pub pools: &'a ErasureServerPools,
    pub endpoint: Endpoint,
    pub disk: Arc<dyn StorageAPI>,
}

impl FreshDiskHealing<'_> {
pub async fn run(&self) -> Result<()> {
        let Some(mut tracker) = self.load_tracker().await else {
            return Ok(());
        };

        healing_log_event(self.ctx, &format!("Healing drive '{}' - the heal status of the admin API shows the progress.", self.endpoint), &[]);

        let buckets = self.buckets_to_heal().await;
        self.load_usage_totals(&mut tracker).await;

        let (disk_pool, disk_set, disk_index) = self.disk.get_disk_loc();
        (tracker.pool_index, tracker.set_index, tracker.disk_index) = (disk_pool as i64, disk_set as i64, disk_index as i64);
        tracker.set_queued_buckets(&buckets);
        tracker.save(self.pools.deps.app, self.ctx).await?;

        let mut tracker = self.heal_erasure_set(tracker).await?;
        if self.retry_scheduled(&mut tracker).await {
            return Err(AutoHealError::RetryHealing.into());
        }
        self.log_outcome(&tracker);
        self.remove_trackers(&mut tracker).await;
        Ok(())
    }

// Loads the healing tracker of the drive; a tracker that was deleted is none (another drive of the same erasure set with
    // the same healing id has successfully finished healing).
    pub async fn load_tracker(&self) -> Option<HealingTracker> {
        match load_healing_tracker(self.ctx, Some(self.disk.clone()), self.pools.sys(), &V1HealRecords).await {
            Ok(tracker) => Some(tracker),
            Err(error) if error_chain_has(&error, StorageError::FileNotFound) => None,
            Err(error) => {
                healing_log_if(self.ctx, anyhow!("Unable to load healing tracker on '{}': {error}, re-initializing..", self.disk), &[]);
                Some(init_healing_tracker(self.disk.clone(), &must_get_uuid(), self.pools.sys()))
            }
        }
    }

// The buckets in the order they are healed: the system buckets first, then the latest buckets first.
    pub async fn buckets_to_heal(&self) -> Vec<BucketInfo> {
        let meta = self.pools.sys().meta();
        let mut buckets = self.pools.list_buckets(self.ctx, BucketOptions::default()).await.unwrap_or_default();
        // Buckets data are dispersed in multiple pools/sets, make
        // sure to heal all bucket metadata configuration.
        buckets.push(BucketInfo { name: path_join(&[meta, SYS_CONFIG_PREFIX]), ..Default::default() });
        buckets.push(BucketInfo { name: path_join(&[meta, BUCKET_META_PREFIX]), ..Default::default() });

        buckets.sort_by(|left, right| {
            let (left_is_system, right_is_system) = (left.name.starts_with(meta), right.name.starts_with(meta));
            right_is_system.cmp(&left_is_system).then_with(|| right.created.cmp(&left.created))
        });
        buckets
    }

// Load bucket totals
    pub async fn load_usage_totals(&self, tracker: &mut HealingTracker) {
        let erasure_set = self.pools.server_pools[self.endpoint.pool_idx as usize].sets[self.endpoint.set_idx as usize].clone();
        let mut cache = DataUsageCache::default();
        if let Ok(()) = cache.load(&self.ctx.to_token(), erasure_set, DATA_USAGE_CACHE_NAME).await {
            let data_usage_info = cache.dui(DATA_USAGE_ROOT, &[]);
            tracker.objects_total_count = data_usage_info.objects_total_count;
            tracker.objects_total_size = data_usage_info.objects_total_size;
        }
    }

// Start or resume healing of this erasure set.
    pub async fn heal_erasure_set(&self, tracker: HealingTracker) -> Result<HealingTracker> {
        let queued = tracker.queued_buckets.clone();
        // the heal loop shares the tracker (the reference passes *healingTracker); the state it ended with is taken once the heal
        // has returned
        let shared_tracker = Arc::new(SharedHealingTracker::new(tracker, self.pools.deps.app));
        let erasure_set = &self.pools.server_pools[self.endpoint.pool_idx as usize].sets[self.endpoint.set_idx as usize];
        let heal_result = erasure_set.heal_erasure_set(self.ctx, &queued, shared_tracker.clone()).await;
        let tracker = shared_tracker.snapshot();
        heal_result?;
        Ok(tracker)
    }

// If objects have failed healing, a retry is scheduled upto 3 times before giving up; returns whether one was.
    pub async fn retry_scheduled(&self, tracker: &mut HealingTracker) -> bool {
        if tracker.items_failed == 0 || tracker.retry_attempts >= 4 {
            return false;
        }
        tracker.retry_attempts += 1;

        healing_log_event(self.ctx, &format!("Healing of drive '{}' is incomplete, retrying {} time (healed: {}, skipped: {}, failed: {}).", self.disk,
            units::ordinal(tracker.retry_attempts as i64), tracker.items_healed, tracker.items_skipped, tracker.items_failed), &[]);

        tracker.reset_healing();
        if let Err(error) = tracker.update(self.pools.deps.app, self.ctx).await {
            bug_log_if(self.ctx, error, &[]);
        }
        true
    }

pub fn log_outcome(&self, tracker: &HealingTracker) {
        let (disk, healed, skipped, failed) = (&self.disk, tracker.items_healed, tracker.items_skipped, tracker.items_failed);
        let message = if failed > 0 {
            format!("Healing of drive '{}' is incomplete, retried {} times (healed: {}, skipped: {}, failed: {}).", disk, tracker.retry_attempts, healed, skipped, failed)
        } else if tracker.retry_attempts > 0 {
            format!("Healing of drive '{}' is complete, retried {} times (healed: {}, skipped: {}).", disk, tracker.retry_attempts - 1, healed, skipped)
        } else {
            format!("Healing of drive '{}' is finished (healed: {}, skipped: {}).", disk, healed, skipped)
        };
        healing_log_event(self.ctx, &message, &[]);
    }

// Removes the tracker (.healing.bin) from this drive and from all drives of the set with a similar heal-id.
    pub async fn remove_trackers(&self, tracker: &mut HealingTracker) {
        if tracker.heal_id.is_empty() { // HealID was empty only before Feb 2023
            if let Err(error) = tracker.delete(self.ctx).await {
                bug_log_if(self.ctx, error, &[]);
            }
            return;
        }

        // the endpoint is the one of a drive of this node, so its pool and set exist
        let disks = self.pools.server_pools[self.endpoint.pool_idx as usize].sets[self.endpoint.set_idx as usize].get_disks();
        for disk in disks.iter().filter(|disk| disk.is_some()) {
            self.finish_tracker_of(disk.clone(), &tracker.heal_id).await;
        }
    }

// Marks the healing tracker of the drive finished when it belongs to the same healing.
    pub async fn finish_tracker_of(&self, disk: Option<Arc<dyn StorageAPI>>, heal_id: &str) {
        let mut tracker = match load_healing_tracker(self.ctx, disk, self.pools.sys(), &V1HealRecords).await {
            Ok(tracker) => tracker,
            Err(error) => {
                if !error_chain_has(&error, StorageError::FileNotFound) {
                    healing_log_if(self.ctx, error, &[]);
                }
                return;
            }
        };
        if tracker.heal_id == heal_id {
            tracker.finished = true;
            let _ = tracker.update(self.pools.deps.app, self.ctx).await;
        }
    }
}
