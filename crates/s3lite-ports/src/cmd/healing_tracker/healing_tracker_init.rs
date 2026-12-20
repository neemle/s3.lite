use s3lite_time::Timestamp;
use s3lite_stored_model::HealProgress;
use crate::ports::heal::HealRecords;
use crate::ports::storage::StorageAPI;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_types::reloc::misc::BUCKET_META_PREFIX;
use anyhow::anyhow;
use crate::prelude::Result;
use std::sync::Arc;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use crate::cmd::healing_tracker::HEALING_TRACKER_FILENAME;
use crate::cmd::healing_tracker::HealingTracker;

// loadHealingTracker will load the healing tracker from the supplied disk.
// The disk ID will be validated against the loaded one.
pub async fn load_healing_tracker(ctx: &Ctx, disk: Option<Arc<dyn StorageAPI>>, sys_dirs: &SysDirs, records: &dyn HealRecords) -> Result<HealingTracker> {
    let Some(disk) = disk else { return Err(anyhow!("loadHealingTracker: nil drive given")) };
    let disk_id = disk.get_disk_id()?;
    let contents = disk.read_all(ctx, sys_dirs.meta().to_string(),
        path_join(&[BUCKET_META_PREFIX, HEALING_TRACKER_FILENAME])).await?;
    let mut tracker = HealingTracker::default();
    let mut progress = HealProgress::default();
    records.decode_progress(&contents, &mut progress).and_then(|()| tracker.restore_progress(progress))?;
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
