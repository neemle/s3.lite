use crate::cmd::StorageAPI;
use s3lite_admin_types as admin_types;
use std::sync::Arc;
use crate::cmd::{
    CachedFolder, GetSizeFn, ScannerService,
};
use s3lite_types::reloc::usage_cache::{
    DataUsageCache,
    DataUsageEntry,
};
use anyhow::Result;
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;
use crate::data_scanner::folder_scan::FolderScan;

pub struct FolderScanner {
    pub svc: ScannerService,
    pub root: String,
    pub get_size: GetSizeFn,
    pub old_cache: DataUsageCache,
    pub new_cache: DataUsageCache,
    pub update_cache: DataUsageCache,

    pub data_usage_scanner_debug: bool,
    pub heal_object_select: u32, // Do a heal check on an object once every n cycles. Must divide into healFolderInclude
    pub scan_mode: admin_types::HealScanMode,

    pub we_sleep: Arc<dyn Fn() -> bool + Send + Sync>,
    pub should_heal: Arc<dyn Fn() -> bool + Send + Sync>,

    pub disks: Vec<Arc<dyn StorageAPI>>,
    pub disks_quorum: usize,

    // If set updates will be sent regularly to this channel.
    // Will not be closed when returned.
    pub updates: Option<mpsc::Sender<DataUsageEntry>>,
    pub last_update: Timestamp,

    // updateCurrentPath should be called whenever a new path is scanned.
    pub update_current_path: Arc<dyn Fn(&str) + Send + Sync>,
}

impl FolderScanner {
// sendUpdate() should be called on a regular basis when the newCache contains more recent total than previously.
    // May or may not send an update upstream.
    pub(crate) fn send_update(&mut self) {
        // Send at most an update every minute.
        if self.updates.is_none() || (Timestamp::now() - self.last_update).num_seconds() < 60 {
            return;
        }
        if let Some(flat) = self.update_cache.size_recursive(&self.new_cache.info.name) {
            let _ = self.updates.as_ref().unwrap().try_send(flat.clone_());
            self.last_update = Timestamp::now();
        }
    }
}

impl FolderScanner {
// scanFolder will scan the provided folder.
    // Files found in the folders will be added to f.newCache.
    // If final is provided folders will be put into f.newFolders or f.existingFolders.
    // If final is not provided the folders found are returned from the function.
    pub fn scan_folder<'a>(&'a mut self, ctx: &'a Ctx, folder: CachedFolder, into: &'a mut DataUsageEntry) -> futures::future::BoxFuture<'a, Result<()>> {
        Box::pin(async move { FolderScan::new(self, ctx, folder, into).run().await })
    }
}
