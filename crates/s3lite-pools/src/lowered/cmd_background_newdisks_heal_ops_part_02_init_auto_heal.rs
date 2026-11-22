//! Items lowered out of `cmd/background_newdisks_heal_ops/part_02_init_auto_heal` so that the crates form a DAG (services split, phase A).

use crate::cmd::{DataUsageCacheIO, DataUsageCacheUsage};
use crate::cmd::lowered::cmd_background_newdisks_heal_ops_part_01_default_monitor_new_disk_interval::HealingTrackerPersist;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use crate::cmd::RuntimeState;
use std::sync::Arc;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use s3lite_types::cmd::BucketInfo;
use s3lite_types::cmd::BucketOptions;
use crate::cmd::DATA_USAGE_CACHE_NAME;
use s3lite_types::reloc::usage_cache::DATA_USAGE_ROOT;
use crate::cmd::DEFAULT_MONITOR_NEW_DISK_INTERVAL;
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_types::cmd::DiskInfoOptions;
use s3lite_types::cmd::Endpoint;
use s3lite_types::cmd::Endpoints;
use s3lite_types::domain::types::ErasureError;
use crate::cmd::ErasureServerPools;
use anyhow::Error;
use s3lite_ports::cmd::HealingTracker;
use s3lite_ports::cmd::LocalDrives;
use s3lite_types::cmd::OperationTimedOut;
use anyhow::Result;
use s3lite_types::reloc::misc::SYS_CONFIG_PREFIX;
use crate::cmd::SharedHealingTracker;
use s3lite_types::cmd::StorageError;
use anyhow::anyhow;
use crate::cmd::bug_log_if;
use crate::cmd::get_storage_via_endpoint;
use crate::cmd::healing_log_event;
use crate::cmd::healing_log_if;
use crate::cmd::init_background_healing;
use s3lite_ports::cmd::init_healing_tracker;
use s3lite_ports::cmd::load_healing_tracker;
use s3lite_types::reloc::misc::must_get_uuid;
use crate::cmd::print_endpoint_error;
use s3lite_ctx::Ctx;
use crate::internal::config;
use s3lite_kernel::pkg::env;
use s3lite_kernel::domain::kernel::units;
use s3lite_rt::supervisor::spawn_supervised;

// Does the error chain hold an error with the message of `sentinel`?
pub(crate) fn error_chain_has(error: &Error, sentinel: impl std::fmt::Display) -> bool {
    let sentinel_message = sentinel.to_string();
    error.chain().any(|cause| cause.to_string() == sentinel_message)
}

pub async fn init_auto_heal(ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>) {
    let Some(pools) = obj_api.as_any().downcast_ref::<ErasureServerPools>() else {
        return;
    };

    let heal = pools.deps.heal;
    init_background_healing(pools.deps.app, ctx, obj_api.clone()).await; // start quick background healing
    if env::get_value("_S3LITE_AUTO_DRIVE_HEALING", config::ENABLE_ON) == config::ENABLE_ON {
        heal.background_heal_state.push_heal_local_disks(&get_local_disks_to_heal(&pools.deps.drives, pools.deps.rt).await);
        spawn_disk_monitor(ctx, obj_api.clone());
    }
    spawn_mrf_routines(ctx, obj_api.clone(), pools);
}

// Starts the routine that heals the disks that are replaced while the server runs.
pub(crate) fn spawn_disk_monitor(ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>) {
    let monitor_ctx = ctx.clone();
    spawn_supervised("monitor local disks and heal", ctx.to_token(), move || {
        let (ctx, obj_api) = (monitor_ctx.clone(), obj_api.clone());
        async move { monitor_local_disks_and_heal(&ctx, obj_api.as_any().downcast_ref::<ErasureServerPools>().unwrap()).await }
    });
}

// Starts the routines of the most-recent-failure state: persisting it and healing what it lists.
pub(crate) fn spawn_mrf_routines(ctx: &Ctx, _obj_api: Arc<dyn ObjectLayer>, pools: &ErasureServerPools) {
    let heal = pools.deps.heal;
    let drives = pools.deps.drives.clone();
    let sys = pools.sys().clone();
    let meta_dir = sys.meta().to_string();
    spawn_supervised("MRF persistence", ctx.to_token(), move || {
        let (drives, sys) = (drives.clone(), sys.clone());
        async move { heal.mrf_state.start_mrf_persistence(&drives, &sys).await }
    });
    spawn_supervised("MRF heal routine", ctx.to_token(), move || {
        let (background_heal, meta_dir) = (heal.background_heal_state.clone(), meta_dir.clone());
        async move { heal.mrf_state.heal_routine(background_heal, &meta_dir).await }
    });
}

pub async fn get_local_disks_to_heal(drives: &LocalDrives, runtime: &RuntimeState) -> Endpoints {
    let mut disks_to_heal: Vec<Endpoint> = Vec::new();
    let local_drives = drives.snapshot();
    for disk in local_drives.iter().flatten() {
        let disk_info = disk.disk_info(&Ctx::default(), DiskInfoOptions::default()).await;
        if let Err(error) = disk_info
            && error_chain_has(&error, StorageError::UnformattedDisk) {
                disks_to_heal.push(disk.endpoint());
                continue;
            }
        if let Some(healing) = disk.healing()
            && !healing.finished {
                disks_to_heal.push(disk.endpoint());
            }
    }
    if disks_to_heal.len() == runtime.endpoints.read().n_endpoints() {
        // When all disks == all command line endpoints
        // this is a fresh setup, no need to trigger healing.
        return Endpoints::default();
    }
    Endpoints(disks_to_heal)
}

// Can the drive be healed? A root drive is skipped (false), an unformatted drive is healed (true), any other failure is an error.
pub(crate) async fn check_drive_healable(ctx: &Ctx, disk: &Arc<dyn StorageAPI>) -> Result<bool> {
    let Err(error) = disk.disk_info(ctx, DiskInfoOptions::default()).await else {
        return Ok(true);
    };
    if error_chain_has(&error, StorageError::DriveIsRoot) {
        // This is a root drive, ignore and move on
        return Ok(false);
    }
    if !error_chain_has(&error, StorageError::UnformattedDisk) {
        return Err(error);
    }
    Ok(true)
}

pub async fn heal_fresh_disk(ctx: &Ctx, erasure_server_pools: &ErasureServerPools, endpoint: Endpoint) -> Result<()> {
    let (pool_idx, set_idx) = (endpoint.pool_idx, endpoint.set_idx);
    let Some(disk) = get_storage_via_endpoint(&erasure_server_pools.deps.drives, &endpoint) else {
        return Err(anyhow!("Unexpected error disk must be initialized by now after formatting: {endpoint}"));
    };

    if !check_drive_healable(ctx, &disk).await? {
        return Ok(());
    }

    // Prevent parallel erasure set healing
    let locker = erasure_server_pools.new_ns_lock(erasure_server_pools.sys().meta(), &format!("new-drive-healing/{pool_idx}/{set_idx}"));
    let lock_context = match locker.get_lock(ctx, &erasure_server_pools.deps.heal.new_disk_healing_timeout).await {
        Ok(lock_context) => lock_context,
        Err(error) => {
            return Err(anyhow!("Healing of drive '{}' on {} pool, belonging to {} erasure set already in progress: {}",
                disk, units::ordinal(pool_idx + 1), units::ordinal(set_idx + 1), error));
        }
    };
    let locked_ctx = lock_context.context();
    scopeguard::defer! { locker.unlock_exclusive(lock_context.clone()); }

    FreshDiskHealing { ctx: &locked_ctx, pools: erasure_server_pools, endpoint, disk }.run().await
}

// The healing of one replaced drive, under the lock of its erasure set: the tracker on the drive records the progress.
pub(crate) struct FreshDiskHealing<'a> {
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
        self.remove_trackers(&mut tracker).await
    }

    // Loads the healing tracker of the drive; a tracker that was deleted is none (another drive of the same erasure set with
    // the same healing id has successfully finished healing).
    pub(crate) async fn load_tracker(&self) -> Option<HealingTracker> {
        match load_healing_tracker(self.ctx, Some(self.disk.clone()), self.pools.sys()).await {
            Ok(tracker) => Some(tracker),
            Err(error) if error_chain_has(&error, StorageError::FileNotFound) => None,
            Err(error) => {
                healing_log_if(self.ctx, anyhow!("Unable to load healing tracker on '{}': {error}, re-initializing..", self.disk), &[]);
                Some(init_healing_tracker(self.disk.clone(), &must_get_uuid(), self.pools.sys()))
            }
        }
    }

    // The buckets in the order they are healed: the system buckets first, then the latest buckets first.
    pub(crate) async fn buckets_to_heal(&self) -> Vec<BucketInfo> {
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
    pub(crate) async fn load_usage_totals(&self, tracker: &mut HealingTracker) {
        let erasure_set = self.pools.server_pools[self.endpoint.pool_idx as usize].sets[self.endpoint.set_idx as usize].clone();
        let mut cache = DataUsageCache::default();
        if let Ok(()) = cache.load(&self.ctx.to_token(), erasure_set, DATA_USAGE_CACHE_NAME).await {
            let data_usage_info = cache.dui(DATA_USAGE_ROOT, &[]);
            tracker.objects_total_count = data_usage_info.objects_total_count;
            tracker.objects_total_size = data_usage_info.objects_total_size;
        }
    }

    // Start or resume healing of this erasure set.
    pub(crate) async fn heal_erasure_set(&self, tracker: HealingTracker) -> Result<HealingTracker> {
        let queued = tracker.queued_buckets.clone();
        // the heal loop shares the tracker (Go passes *healingTracker); take it back once the heal has returned
        let shared_tracker = Arc::new(SharedHealingTracker::new(tracker, self.pools.deps.app));
        let erasure_set = &self.pools.server_pools[self.endpoint.pool_idx as usize].sets[self.endpoint.set_idx as usize];
        let heal_result = erasure_set.heal_erasure_set(self.ctx, &queued, shared_tracker.clone()).await;
        let tracker = match Arc::try_unwrap(shared_tracker) {
            Ok(shared) => shared.into_inner(),
            Err(shared) => shared.snapshot(),
        };
        heal_result?;
        Ok(tracker)
    }

    // If objects have failed healing, a retry is scheduled upto 3 times before giving up; returns whether one was.
    pub(crate) async fn retry_scheduled(&self, tracker: &mut HealingTracker) -> bool {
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

    pub(crate) fn log_outcome(&self, tracker: &HealingTracker) {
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
    pub(crate) async fn remove_trackers(&self, tracker: &mut HealingTracker) -> Result<()> {
        if tracker.heal_id.is_empty() { // HealID was empty only before Feb 2023
            if let Err(error) = tracker.delete(self.ctx).await {
                bug_log_if(self.ctx, error, &[]);
            }
            return Ok(());
        }

        let disks = self.pools.get_disks(self.endpoint.pool_idx as usize, self.endpoint.set_idx as usize)?;
        for disk in disks.iter().filter(|disk| disk.is_some()) {
            self.finish_tracker_of(disk.clone(), &tracker.heal_id).await;
        }
        Ok(())
    }

    // Marks the healing tracker of the drive finished when it belongs to the same healing.
    pub(crate) async fn finish_tracker_of(&self, disk: Option<Arc<dyn StorageAPI>>, heal_id: &str) {
        let mut tracker = match load_healing_tracker(self.ctx, disk, self.pools.sys()).await {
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

// One tick of the monitor: the replaced disks are formatted and a heal is started for each.
pub async fn heal_replaced_disks(ctx: &Ctx, erasure_server_pools: &ErasureServerPools) {
    let heal_disks = erasure_server_pools.deps.heal.background_heal_state.get_heal_local_disk_endpoints();
    if heal_disks.is_empty() {
        return;
    }

    // Reformat disks immediately
    if let Err(error) = erasure_server_pools.heal_format(&Ctx::default(), false).await
        && !error_chain_has(&error, ErasureError::NoHealRequired) {
            healing_log_if(ctx, error, &[]);
            return;
        }

    for disk in heal_disks.0 {
        spawn_fresh_disk_healing(ctx.clone(), erasure_server_pools.arc(), disk);
    }
}

// Heals one replaced disk in the background; the disk leaves the list of disks to heal only when the heal succeeded.
pub(crate) fn spawn_fresh_disk_healing(ctx: Ctx, erasure_server_pools: Arc<ErasureServerPools>, disk: Endpoint) {
    let heal = erasure_server_pools.deps.heal;
    tokio::spawn(async move {
        heal.background_heal_state.set_disk_healing_status(disk.clone(), true);
        match heal_fresh_disk(&ctx, &erasure_server_pools, disk.clone()).await {
            Ok(()) => heal.background_heal_state.pop_heal_local_disks(&[disk]),
            Err(error) => {
                heal.background_heal_state.set_disk_healing_status(disk.clone(), false);
                let timed_out = s3lite_errkit::find::<_, OperationTimedOut>(&error).is_some();
                let canceled = error_chain_has(&error, "context canceled");
                if !canceled && !timed_out && !s3lite_errkit::has(&error, &AutoHealError::RetryHealing) {
                    print_endpoint_error(erasure_server_pools.deps.rt, &disk, &error, false);
                }
            }
        }
    });
}

// monitorLocalDisksAndHeal - ensures that detected new disks are healed
//  1. Only the concerned erasure set will be listed and healed
//  2. Only the node hosting the disk is responsible to perform the heal
pub async fn monitor_local_disks_and_heal(ctx: &Ctx, erasure_server_pools: &ErasureServerPools) {
    // Perform automatic disk healing when a disk is replaced locally.
    // (Go timer Reset after each fire == sleep per loop iteration)
    loop {
        tokio::select! {
            _ = ctx.cancelled() => {
                return;
            }
            _ = tokio::time::sleep(DEFAULT_MONITOR_NEW_DISK_INTERVAL) => {
                heal_replaced_disks(ctx, erasure_server_pools).await;
            }
        }
    }
}

// Auto heal failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum AutoHealError {
    #[error("some items failed to heal, we will retry healing this drive again")]
    RetryHealing,
}
