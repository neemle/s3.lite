use crate::prelude::*;
use crate::*;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use std::sync::atomic::{AtomicI64, Ordering};
use s3lite_ctx::Ctx;
use crate::erasure_multipart_listing::multipart_scan_set::MultipartScanSet;

// One budget and admission slot cover the entire request, including all pools.
// A slot is released only after the scan workers have actually stopped.
pub struct MultipartScan {
    pub ctx: Ctx,
    pub cancel: Ctx,
    pub remaining: AtomicI64,
    pub metadata_slots: tokio::sync::Semaphore,
    pub preflight: bool,
    // the scan slots this scan holds one of (released by close)
    pub slots: &'static tokio::sync::Semaphore,
    pub sets: parking_lot::Mutex<Vec<MultipartScanSet>>,
}

impl MultipartScan {
pub fn close(&self) {
        (self.cancel).cancel();
        self.slots.add_permits(1); // <-multipartScanSlots
    }

pub async fn list_dir(&self, disk: &dyn StorageAPI, bucket: &str, directory: &str, sys_dirs: &SysDirs) -> Result<Vec<String>> {
        if let Some(_err) = self.ctx.err() {
            return Err(SlowDown {}.into());
        }
        let remaining = self.remaining.load(Ordering::SeqCst);
        if remaining <= 0 {
            return Err(SlowDown {}.into());
        }
        // Request one extra entry to detect overflow, never a silently partial page.
        let entries = disk.list_dir(&self.ctx, bucket.to_string(), StoragePath::new(sys_dirs.multipart().to_string(), directory.to_string()), remaining as isize + 1).await;
        let entries = match entries {
            Err(error) => {
                if s3lite_errkit::has(&error, &StorageError::FileNotFound) {
                    return Ok(Vec::new());
                }
                return Err(error);
            }
            Ok(entries) => entries,
        };
        if self.remaining.fetch_add(-(entries.len() as i64), Ordering::SeqCst) + (-(entries.len() as i64)) < 0 {
            return Err(SlowDown {}.into());
        }
        Ok(entries)
    }

pub async fn list_upload_dirs(&self, disk: &dyn StorageAPI, bucket: &str, sys_dirs: &SysDirs) -> Result<Vec<String>> {
        let mut candidates: Vec<String> = Vec::new();
        for hash_dir in Self::subdirectories(self.list_dir(disk, bucket, "", sys_dirs).await?) {
            for upload_dir in Self::subdirectories(self.list_dir(disk, bucket, &hash_dir, sys_dirs).await?) {
                candidates.push(path_join(&[&hash_dir, &upload_dir]));
            }
        }
        Ok(candidates)
    }

/// The names of the directories among the entries, without the trailing separator.
    fn subdirectories(entries: Vec<String>) -> impl Iterator<Item = String> {
        entries.into_iter().filter_map(|entry| entry.strip_suffix(SLASH_SEPARATOR).map(str::to_string))
    }
}
