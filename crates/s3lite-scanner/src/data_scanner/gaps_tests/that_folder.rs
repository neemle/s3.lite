use crate::cmd::DATA_SCANNER_COMPACT_AT_FOLDERS;
use std::sync::Arc;
use crate::cmd::{CachedFolder, DATA_SCANNER_COMPACT_LEAST_OBJECT, DATA_USAGE_UPDATE_DIR_CYCLES, GetSizeFn, ScannerItem};
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageEntry, SizeSummary, hash_path};
use crate::cmd::ScannerMetric::ScannerMetricYield;
use s3lite_ctx::Ctx;
use crate::data_scanner::gaps_tests::an_object::{folder_scanner, leaked_app, scan_bucket, sized_by_file, totals};
use crate::data_scanner::gaps_tests::tree::Tree;
use crate::data_scanner::gaps_tests::visited::Visited;

mod folder_scans;
mod entry_callbacks_and_rules;

/// The cycle at which the folder is (or is not) among those the scan visits again.
fn cycle_visiting(folder: &str, visited: bool) -> u32 {
    (0..DATA_USAGE_UPDATE_DIR_CYCLES as u32).find(|cycle| hash_path(folder).mod_(*cycle, DATA_USAGE_UPDATE_DIR_CYCLES as u32) == visited).expect("a cycle")
}

use crate::cmd::{FolderScanner, ScannerService};
use crate::data_scanner::folder_listing::FolderListing;
use crate::data_scanner::folder_scan::FolderScan;
use s3lite_sysio::fsmode::FileMode;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use s3lite_types::reloc::usage_cache::{DataUsageCacheInfo, DATA_SCANNER_FORCE_COMPACT_AT_FOLDERS};

fn memory_scanner(get_size: GetSizeFn) -> FolderScanner {
    let cache = DataUsageCache {
        info: DataUsageCacheInfo { name: "archive".into(), ..Default::default() },
        ..Default::default()
    };
    FolderScanner {
        svc: ScannerService::of(leaked_app()),
        root: "memory-root".into(),
        get_size,
        old_cache: cache.clone(),
        new_cache: cache.clone(),
        update_cache: cache,
        data_usage_scanner_debug: false,
        heal_object_select: 0,
        scan_mode: s3lite_admin_types::HEAL_NORMAL_SCAN,
        we_sleep: Arc::new(|| false),
        should_heal: Arc::new(|| false),
        disks: Vec::new(),
        disks_quorum: 0,
        updates: None,
        last_update: Timestamp::default(),
        update_current_path: Arc::new(|_| {}),
    }
}

fn memory_folder<'a>(
    scanner: &'a mut FolderScanner,
    ctx: &'a Ctx,
    into: &'a mut DataUsageEntry,
    name: &str,
) -> FolderScan<'a> {
    let folder = CachedFolder {
        name: name.into(),
        parent: name.rsplit_once('/').map(|(parent, _)| hash_path(parent)),
        object_heal_prob_div: 1,
    };
    FolderScan {
        scanner,
        ctx,
        folder,
        into,
        this_hash: hash_path(name),
        log_prefix: String::new(),
    }
}
