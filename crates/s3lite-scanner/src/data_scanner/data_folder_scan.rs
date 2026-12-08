use crate::cmd::StorageAPI;
use s3lite_admin_types as admin_types;
use std::sync::Arc;
use crate::cmd::{
    CachedFolder,
    DATA_SCANNER_COMPACT_AT_CHILDREN, FolderScanner, GetSizeFn, ScannerService,
};
use s3lite_types::reloc::usage_cache::{
    DATA_USAGE_ROOT, DataUsageCache,
    DataUsageEntry,
};
use s3lite_types::cmd::DiskInfoOptions;
use anyhow::{Result, anyhow};
use s3lite_time::Timestamp;
use std::sync::atomic::{AtomicBool, Ordering};
use s3lite_ctx::Ctx;
use s3lite_xl_storage::cmd::XlStorage;
use s3lite_kernel::domain::kernel::miscutil::utc_now;

#[cfg(test)]
#[path = "data_folder_scan_tests.rs"]
mod data_folder_scan_tests;

// Cache structure and compaction:
//
// A cache structure will be kept with a tree of usages.
// The cache is a tree structure where each keeps track of its children.
//
// An uncompacted branch contains a count of the files only directly at the
// branch level, and contains link to children branches or leaves.
//
// The leaves are "compacted" based on a number of properties.
// A compacted leaf contains the totals of all files beneath it.
//
// A leaf is only scanned once every dataUsageUpdateDirCycles,
// rarer if the bloom filter for the path is clean and no lifecycles are applied.
// Skipped leaves have their totals transferred from the previous cycle.
//
// When selected there is a one in healObjectSelectProb that any object will be chosen for heal scan.
//
// Compaction happens when either:
//
// 1) The folder (and subfolders) contains less than dataScannerCompactLeastObject objects.
// 2) The folder itself contains more than dataScannerCompactAtFolders folders.
// 3) The folder only contains objects and no subfolders.
//
// A bucket root will never be compacted.
//
// Furthermore if a has more than dataScannerCompactAtChildren recursive children (uncompacted folders)
// the tree will be recursively scanned and the branches with the least number of objects will be
// compacted until the limit is reached.
//
// This ensures that any branch will never contain an unreasonable amount of other branches,
// and also that small branches with few objects don't take up unreasonable amounts of space.
// This keeps the cache size at a reasonable size for all buckets.
//
// Whenever a branch is scanned, it is assumed that it will be un-compacted
// before it hits any of the above limits.
// This will make the branch rebalance itself when scanned if the distribution of objects has changed.

// scanDataFolder will scanner the basepath+cache.Info.Name and return an updated cache.
// The returned cache will always be valid, but may not be updated from the existing.
// Before each operation sleepDuration is called which can be used to temporarily halt the scanner.
// If the supplied context is canceled the function will return at the first chance.
pub(crate) struct DataFolderScan {
    pub svc: ScannerService,
    pub disks: Vec<Arc<dyn StorageAPI>>,
    pub drive: Arc<XlStorage>,
    pub cache: DataUsageCache,
    pub get_size: GetSizeFn,
    pub scan_mode: admin_types::HealScanMode,
    pub we_sleep: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl DataFolderScan {
/// Scans the bucket of the cache on the drive. The reference returns (dataUsageCache, error); here the cache is
/// always returned
    /// alongside the result.
    pub async fn run(self, ctx: &Ctx) -> (DataUsageCache, Result<()>) {
        if matches!(self.cache.info.name.as_str(), "" | DATA_USAGE_ROOT) {
            return (self.cache, Err(anyhow!("internal error: root scan attempted")));
        }
        let base_path = self.drive.drive_path.clone();
        let (update_path, close_disk) = self.svc.scanner.scanner_metrics.current_path_updater(&base_path, &self.cache.info.name);
        scopeguard::defer! { close_disk(); }

        let mut folder_scanner = self.folder_scanner(ctx, base_path, Arc::from(update_path));
        // Read top level in bucket.
        if ctx.is_cancelled() {
            return (self.cache, Err(anyhow!("context canceled")));
        }
        let mut root = DataUsageEntry::default();
        let folder = CachedFolder { name: self.cache.info.name.clone(), object_heal_prob_div: 1, parent: None };
        if let Err(error) = folder_scanner.scan_folder(ctx, folder, &mut root).await {
            // No useful information...
            return (self.cache, Err(error));
        }
        folder_scanner.new_cache.force_compact(DATA_SCANNER_COMPACT_AT_CHILDREN);
        folder_scanner.new_cache.info.last_update = utc_now();
        folder_scanner.new_cache.info.next_cycle = self.cache.info.next_cycle;
        (folder_scanner.new_cache, Ok(()))
    }

pub(super) fn folder_scanner(&self, ctx: &Ctx, root: String, update_current_path: Arc<dyn Fn(&str) + Send + Sync>) -> FolderScanner {
        let info = &self.cache.info;
        // Healing runs in XL mode unless the cache skips it.
        let healing = self.svc.node.is_erasure() && !info.skip_healing;
        FolderScanner {
            svc: self.svc,
            root,
            get_size: self.get_size.clone(),
            old_cache: self.cache.clone(),
            new_cache: DataUsageCache { info: info.clone(), ..Default::default() },
            update_cache: DataUsageCache { info: info.clone(), ..Default::default() },
            data_usage_scanner_debug: false,
            // Do a heal check on an object once every n cycles. Must divide into healFolderInclude
            heal_object_select: if healing { self.svc.scanner.heal_object_select.load(Ordering::SeqCst) } else { 0 },
            scan_mode: self.scan_mode,
            we_sleep: self.we_sleep.clone(),
            should_heal: self.should_heal(ctx, healing),
            updates: info.updates.clone(),
            last_update: Timestamp::default(),
            update_current_path,
            disks: self.disks.clone(),
            disks_quorum: self.disks.len() / 2,
        }
    }

/// Whether the objects of the drive are to be checked for healing: on while the scan heals, and off for good once
    /// the drive reports that it is healing itself.
    pub(super) fn should_heal(&self, ctx: &Ctx, healing: bool) -> Arc<dyn Fn() -> bool + Send + Sync> {
        let enabled = AtomicBool::new(healing);
        let drive = self.drive.clone();
        let ctx = ctx.clone();
        Arc::new(move || -> bool {
            if !enabled.load(Ordering::SeqCst) {
                return false;
            }
            // TODO(port): drive.DiskInfo is async in Rust; blocking call from sync closure
            let disk_info = s3lite_rt::block_on(drive.disk_info(&ctx, DiskInfoOptions::default())).unwrap_or_default();
            if disk_info.healing {
                enabled.store(false, Ordering::SeqCst);
            }
            !disk_info.healing
        })
    }
}
