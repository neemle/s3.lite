use s3lite_heal::HealSlots;
use std::sync::Arc;
use crate::cmd::{
    BG_HEALING_UUID, CachedFolder,
    DATA_SCANNER_COMPACT_LEAST_OBJECT,
    DATA_USAGE_UPDATE_DIR_CYCLES,
};
use s3lite_types::reloc::usage_cache::{
    DataUsageEntry, DataUsageHash, DataUsageHashMap, hash_path,
};
use std::collections::HashMap;
use crate::cmd::ScannerMetric::{
    ScannerMetricCompactFolder, ScannerMetricScanFolder,
};
use crate::data_scanner::folder_scan::FolderScan;
use crate::data_scanner::abandoned_healer::AbandonedHealer;

impl<'a> FolderScan<'a> {
/// Scan new...
    pub(super) async fn scan_new_folders(&mut self, folders: Vec<CachedFolder>) {
        for folder in folders {
            let hash = hash_path(&folder.name);
            self.register_new_folder(&hash);
            self.scan_subfolder(folder, "new").await;
            self.adopt_new_folder(&hash);
        }
    }

/// Whether the update cache tracks this folder or an ancestor of it (as a compacted entry or as the root).
    pub(super) fn update_cache_tracks_folder(&self) -> bool {
        let cache = &self.scanner.update_cache;
        let root = hash_path(&cache.info.name);
        let mut parent = self.this_hash.clone();
        while parent != root {
            if cache.find(&parent.key()).is_none_or(|entry| entry.compacted) {
                return true;
            }
            let Some(next) = cache.search_parent(&parent) else {
                return true;
            };
            parent = next;
        }
        false
    }

/// Add new folders to the update tree so totals update for these.
    pub(super) fn register_new_folder(&mut self, hash: &DataUsageHash) {
        if self.into.compacted | self.update_cache_tracks_folder() {
            return;
        }
        // Add non-compacted empty entry.
        self.scanner.update_cache.replace_hashed(hash, Some(&self.this_hash), DataUsageEntry::default());
    }

/// Add new folders if this is new and we don't have existing.
    pub(super) fn adopt_new_folder(&mut self, hash: &DataUsageHash) {
        if self.into.compacted {
            return;
        }
        let parent = self.scanner.update_cache.find(&self.this_hash.key());
        if parent.is_some_and(|entry| !entry.compacted) {
            self.scanner.update_cache.delete_recursive(hash);
            self.scanner.update_cache.copy_with_children(&self.scanner.new_cache, hash, Some(&self.this_hash));
        }
    }

/// Scan existing...
    pub(super) async fn scan_existing_folders(&mut self, folders: Vec<CachedFolder>) {
        for mut folder in folders {
            if self.transfer_unchanged(&mut folder) {
                continue;
            }
            self.scan_subfolder(folder, "existing").await;
        }
    }

/// Check if we should skip scanning folder...
    /// We can only skip if we are not indexing into a compacted destination
    /// and the entry itself is compacted. Returns whether the totals of the folder were transferred.
    pub(super) fn transfer_unchanged(&mut self, folder: &mut CachedFolder) -> bool {
        let hash = hash_path(&folder.name);
        if self.into.compacted | !self.scanner.old_cache.is_compacted(&hash) {
            return false;
        }
        if !hash.mod_(self.scanner.old_cache.info.next_cycle, DATA_USAGE_UPDATE_DIR_CYCLES as u32) {
            // Transfer and add as child...
            self.scanner.new_cache.copy_with_children(&self.scanner.old_cache, &hash, folder.parent.as_ref());
            self.into.add_child(&hash);
            return true;
        }
        // Adjust the probability of healing.
        // This first removes lowest x from the mod check and makes it x times more likely.
        // So if duudc = 10 and we want heal check every 50 cycles, we check
        // if (cycle/10) % (50/10) == 0, which would make heal checks run once every 50 cycles,
        // if the objects are pre-selected as 1:10.
        folder.object_heal_prob_div = DATA_USAGE_UPDATE_DIR_CYCLES as u32;
        false
    }

/// Scans a subfolder with the current path and the metrics of the scan.
    pub(super) async fn scan_subfolder(&mut self, folder: CachedFolder, kind: &str) {
        (self.scanner.update_current_path)(&folder.name);
        let svc = self.scanner.svc;
        let stop_fn = svc.log_metric(ScannerMetricScanFolder, &[&self.scanner.root, &folder.name]);
        self.scan_child(folder).await;
        stop_fn(HashMap::from([("type".to_string(), kind.to_string())]));
    }

/// Scans a subfolder into the entry (compacted) or into a scratch entry that becomes a child.
    pub(super) async fn scan_child(&mut self, folder: CachedFolder) {
        if self.ctx.is_cancelled() {
            return;
        }
        let scanned = if self.into.compacted {
            self.scanner.scan_folder(self.ctx, folder.clone(), &mut *self.into).await.is_ok()
        } else {
            let mut scratch = DataUsageEntry { compacted: false, ..Default::default() };
            self.scanner.scan_folder(self.ctx, folder.clone(), &mut scratch).await.is_ok()
        };
        if !scanned | self.into.compacted {
            return;
        }
        let hash = DataUsageHash(folder.name.clone());
        self.into.add_child(&hash);
        // We scanned a folder, optionally send update.
        self.scanner.update_cache.delete_recursive(&hash);
        self.scanner.update_cache.copy_with_children(&self.scanner.new_cache, &hash, folder.parent.as_ref());
        self.scanner.send_update();
    }

/// Whatever remains in 'abandoned' are folders at this level that existed in the previous run but wasn't found now.
    ///
    /// This may be because of 2 reasons:
    ///
    /// 1) The folder/object was deleted.
    /// 2) We come from another disk and this disk missed the write.
    ///
    /// We therefore perform a heal check.
    /// If that doesn't bring it back we remove the folder and assume it was deleted.
    /// This means that the next run will not look for it.
    pub(super) async fn heal_abandoned(&mut self, abandoned: DataUsageHashMap) {
        // If we are not heal scanning, return now.
        if abandoned.is_empty() || !(self.scanner.should_heal)() {
            return;
        }
        if self.scanner.disks.is_empty() | (self.scanner.disks_quorum == 0) {
            return;
        }
        let sequence = match self.scanner.svc.heal.background_heal_state().get_heal_sequence_by_token(BG_HEALING_UUID) {
            (Some(cached), true) => cached,
            _ => return,
        };
        let healer = Arc::new(AbandonedHealer::new(self.scanner, sequence));
        for key in abandoned.iter().cloned().collect::<Vec<String>>() {
            if !(self.scanner.should_heal)() {
                break;
            }
            // Add unless healing returned an error.
            if healer.heal_folder(self.ctx, &self.scanner.disks, &key).await {
                self.scan_healed_folder(key).await;
            }
        }
    }

pub(super) async fn scan_healed_folder(&mut self, name: String) {
        let healed = CachedFolder { name, parent: Some(self.this_hash.clone()), object_heal_prob_div: 1 };
        let svc = self.scanner.svc;
        let stop_fn = svc.log_metric(ScannerMetricScanFolder, &[&self.scanner.root, &healed.name, "HEALED"]);
        self.scan_child(healed).await;
        stop_fn(HashMap::from([("type".to_string(), "healed".to_string())]));
    }

/// Compact the folder when it only holds few objects or only objects.
    pub(super) fn compact_folder(&mut self) {
        if self.into.compacted | (self.scanner.new_cache.info.name == self.folder.name) {
            return;
        }
        let mut flat = self.scanner.new_cache.size_recursive(&self.this_hash.key()).unwrap();
        flat.compacted = true;
        if !self.is_compactable(&flat) {
            return;
        }
        let svc = self.scanner.svc;
        let stop = svc.log_metric(ScannerMetricCompactFolder, &[&self.folder.name]);
        self.scanner.new_cache.delete_recursive(&self.this_hash);
        self.scanner.new_cache.replace_hashed(&self.this_hash, self.folder.parent.as_ref(), flat.clone());
        let mut totals: HashMap<String, String> = HashMap::from([
            ("objects".to_string(), flat.objects.to_string()),
            ("size".to_string(), flat.size.to_string()),
        ]);
        if flat.versions > 0 {
            totals.insert("versions".to_string(), flat.versions.to_string());
        }
        stop(totals);
    }

pub(super) fn is_compactable(&self, flat: &DataUsageEntry) -> bool {
        if (flat.objects as usize) < DATA_SCANNER_COMPACT_LEAST_OBJECT {
            return true;
        }
        // Compact if we only have objects as children...
        let cache = &self.scanner.new_cache.cache;
        self.into.children.iter().all(|child| cache.get(child).is_none_or(|existing| existing.children.is_empty() & (existing.objects <= 1)))
    }

/// Replace if existed before.
    pub(super) fn refresh_update_cache(&mut self) {
        let key = self.this_hash.key();
        let flat = self.scanner.update_cache.cache.contains_key(&key)
            .then(|| self.scanner.new_cache.size_recursive(&key))
            .flatten();
        if let Some(flat) = flat {
            self.scanner.update_cache.delete_recursive(&self.this_hash);
            self.scanner.update_cache.replace_hashed(&self.this_hash, self.folder.parent.as_ref(), flat);
        }
    }
}
