use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::data_usage_cache::DataUsageCacheIO;
use s3lite_bucket_rules::domain::bucket_rules::replication;
use s3lite_erasure::env::EngineHost;
use s3lite_hash::internal::hash;
use s3lite_heal::heal_ports::HealSlots;
use s3lite_kernel::domain::kernel::hostaddr::resolve;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::{BucketVersioningQueries, heal, host, scanner};
use s3lite_service_core::cmd::hub_ports::TierLookup;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::sync::Arc;
use crate::cmd::AuditLogOptions;
use crate::cmd::BG_HEALING_UUID;
use crate::cmd::CachedFolder;
use crate::cmd::DATA_SCANNER_COMPACT_AT_CHILDREN;
use crate::cmd::DATA_SCANNER_COMPACT_AT_FOLDERS;
use crate::cmd::DATA_SCANNER_COMPACT_LEAST_OBJECT;
use s3lite_types::reloc::usage_cache::DATA_SCANNER_FORCE_COMPACT_AT_FOLDERS;
use crate::cmd::DATA_SCANNER_SLEEP_PER_FOLDER;
use crate::cmd::DATA_USAGE_UPDATE_DIR_CYCLES;
use s3lite_types::reloc::usage_cache::DataUsageEntry;
use s3lite_types::reloc::usage_cache::DataUsageHash;
use s3lite_types::reloc::usage_cache::DataUsageHashMap;
use anyhow::Error;
use crate::cmd::EventArgs;
use s3lite_types::cmd::FileInfo;
use s3lite_sysio::fsmode::FileMode;
use crate::cmd::FolderScanner;
use std::collections::HashMap;
use crate::cmd::HealSequence;
use crate::cmd::HealSource;
use s3lite_metacache::cmd::ListPathRawOptions;
use s3lite_metacache::cmd::MetaCacheEntries;
use s3lite_metacache::cmd::MetaCacheEntry;
use s3lite_metacache::cmd::MetadataResolutionParams;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::usage_cache::ReplicationConfig;
use anyhow::Result;
use crate::cmd::ScannerItem;
use crate::cmd::ScannerMetric::ScannerMetricCheckMissing;
use crate::cmd::ScannerMetric::ScannerMetricCompactFolder;
use crate::cmd::ScannerMetric::ScannerMetricHealAbandonedObject;
use crate::cmd::ScannerMetric::ScannerMetricHealAbandonedVersion;
use crate::cmd::ScannerMetric::ScannerMetricScanFolder;
use crate::cmd::ScannerService;
use s3lite_types::reloc::usage_cache::SizeSummary;
use crate::cmd::SleeperWait;
use s3lite_types::cmd::StorageError;
use anyhow::anyhow;
use crate::cmd::audit_log_internal;
use s3lite_types::reloc::usage_cache::hash_path;
use s3lite_types::cmd::is_err_object_not_found;
use s3lite_types::cmd::is_err_version_not_found;
use s3lite_kernel::domain::kernel::bucketname::is_reserved_or_invalid_bucket;
use s3lite_metacache::cmd::list_path_raw;
use s3lite_kernel::domain::kernel::objnames::path2_bucket_object;
use s3lite_kernel::domain::kernel::objnames::path2_bucket_object_with_base_path;
use s3lite_kernel::domain::kernel::objnames::path_clean;
use s3lite_xl_storage::cmd::read_dir_fn;
use crate::cmd::scanner_log_if;
use crate::cmd::send_event_to;
use std::sync::atomic::{AtomicBool, Ordering};
use s3lite_ctx::Ctx;
use s3lite_admin_types as admin_types;
use s3lite_bucket_rules::internal::bucket::lifecycle;
use s3lite_kernel::domain::kernel::color;
use crate::internal::event;
use s3lite_config::pkg::console;
use s3lite_kernel::domain::kernel::pathx;

impl FolderScanner {
    // scanFolder will scan the provided folder.
    // Files found in the folders will be added to f.newCache.
    // If final is provided folders will be put into f.newFolders or f.existingFolders.
    // If final is not provided the folders found are returned from the function.
    pub fn scan_folder<'a>(&'a mut self, ctx: &'a Ctx, folder: CachedFolder, into: &'a mut DataUsageEntry) -> futures::future::BoxFuture<'a, Result<()>> {
        Box::pin(async move { FolderScan::new(self, ctx, folder, into).run().await })
    }
}

/// The lifecycle and replication rules in force for the prefix of a folder.
struct PrefixRules {
    life_cycle: Option<Arc<lifecycle::Lifecycle>>,
    replication: ReplicationConfig,
}

/// An entry of the folder in the bucket namespace.
struct FolderEntry {
    name: String,
    bucket: String,
    prefix: String,
}

/// What the listing of a folder found: the subfolders (known and new), whether it holds objects, and the children of
/// the previous cycle that the listing did not see (the candidates of the heal check).
#[derive(Default)]
struct FolderListing {
    existing: Vec<CachedFolder>,
    new: Vec<CachedFolder>,
    found_objects: bool,
    abandoned: DataUsageHashMap,
}

impl FolderListing {
    fn total_folders(&self) -> usize {
        self.existing.len() + self.new.len()
    }
}

/// One scan of a folder: lists it, sizes its objects, scans the subfolders and compacts the result.
struct FolderScan<'a> {
    scanner: &'a mut FolderScanner,
    ctx: &'a Ctx,
    folder: CachedFolder,
    into: &'a mut DataUsageEntry,
    this_hash: DataUsageHash,
    log_prefix: String,
}

impl<'a> FolderScan<'a> {
    fn new(scanner: &'a mut FolderScanner, ctx: &'a Ctx, folder: CachedFolder, into: &'a mut DataUsageEntry) -> Self {
        let this_hash = hash_path(&folder.name);
        Self { scanner, ctx, folder, into, this_hash, log_prefix: color::green("folder-scanner:") }
    }

    async fn run(mut self) -> Result<()> {
        // Store initial compaction state.
        let was_compacted = self.into.compacted;
        self.scan_entries().await?;
        if !was_compacted {
            self.scanner.new_cache.replace_hashed(&self.this_hash, self.folder.parent.as_ref(), self.into.clone());
        }
        self.compact_folder();
        // Compact if too many children...
        if !self.into.compacted {
            let is_bucket_root = self.scanner.new_cache.info.name != self.folder.name;
            self.scanner.new_cache.reduce_children_of(&self.this_hash, DATA_SCANNER_COMPACT_AT_CHILDREN, is_bucket_root);
        }
        if !was_compacted {
            self.refresh_update_cache();
        }
        Ok(())
    }

    fn debug(&self, message: std::fmt::Arguments<'_>) {
        if self.scanner.data_usage_scanner_debug {
            console::debugf(&message.to_string());
        }
    }

    /// Lists the folder, then scans the subfolders and heals what vanished.
    async fn scan_entries(&mut self) -> Result<()> {
        if self.ctx.is_cancelled() {
            return Err(anyhow!("context canceled"));
        }
        let rules = self.prefix_rules();
        if (self.scanner.we_sleep)() {
            self.scanner.svc.sleep(self.ctx, DATA_SCANNER_SLEEP_PER_FOLDER).await;
        }
        let mut listing = self.read_folder(&rules)?;
        if listing.found_objects && self.scanner.svc.node.is_erasure() {
            // If we found an object in erasure mode, we skip subdirs (only datadirs)...
            return Ok(());
        }
        self.report_many_folders(&listing);
        self.compact_listing(&mut listing);
        self.transfer_existing(&listing.existing);
        self.scan_new_folders(listing.new).await;
        self.scan_existing_folders(listing.existing).await;
        self.heal_abandoned(listing.abandoned).await;
        Ok(())
    }

    /// The rules of the prefix of the folder.
    fn prefix_rules(&self) -> PrefixRules {
        let (_, prefix) = path2_bucket_object_with_base_path(&self.scanner.root, &self.folder.name);
        let info = &self.scanner.old_cache.info;
        let life_cycle = info.life_cycle.clone().filter(|life_cycle| life_cycle.has_active_rules(&prefix));
        if life_cycle.is_some() {
            self.debug(format_args!("{} Prefix {prefix:?} has active rules\n", self.log_prefix));
        }
        let has_replication = !info.replication.empty() && info.replication.config.as_ref().unwrap().has_active_rules(&prefix, true);
        let replication = if has_replication { info.replication.clone() } else { ReplicationConfig::default() };
        PrefixRules { life_cycle, replication }
    }

    /// Lists the directory of the folder: sizes its objects into the entry and collects its subfolders.
    fn read_folder(&mut self, rules: &PrefixRules) -> Result<FolderListing> {
        let mut listing = FolderListing::default();
        if !self.into.compacted {
            listing.abandoned = self.scanner.old_cache.find_children_copy(&self.this_hash);
        }
        let svc = self.scanner.svc;
        let directory = path_join(&[&self.scanner.root, &self.folder.name]);
        let host: Arc<dyn s3lite_xl_storage::host::XlStorageHost> = svc.host.clone().unwrap_or_else(|| Arc::new(s3lite_xl_storage::host::DefaultXlStorageHost::new()));
        read_dir_fn(&*host, &directory, |entry_name: String, file_mode: FileMode| self.visit_entry(&mut listing, rules, entry_name, file_mode))?;
        Ok(listing)
    }

    fn visit_entry(&mut self, listing: &mut FolderListing, rules: &PrefixRules, entry_name: String, file_mode: FileMode) -> Result<()> {
        // The listing names neither "." nor ".." and an entry name is not empty: the name is always below the folder.
        let name = path_clean(&path_join(&[&self.folder.name, &entry_name]));
        let (bucket, prefix) = path2_bucket_object_with_base_path(&self.scanner.root, &name);
        self.check_bucket(&bucket, &name)?;
        if self.ctx.is_cancelled() {
            return Err(anyhow::Error::new(StorageError::DoneForNow));
        }
        if file_mode.is_dir() {
            self.visit_directory(listing, name);
            return Ok(());
        }
        self.visit_object(listing, rules, FolderEntry { name, bucket, prefix })
    }

    /// Stops the listing when the entry is outside of a valid bucket.
    fn check_bucket(&self, bucket: &str, entry_name: &str) -> Result<()> {
        // The name is below the folder, which is a bucket or below one, so its first element is not empty.
        if is_reserved_or_invalid_bucket(bucket, false, &self.scanner.svc.node.sys_dirs()) {
            self.debug(format_args!("{} invalid bucket: {bucket}, entry: {entry_name}\n", self.log_prefix));
            return Err(anyhow::Error::new(StorageError::DoneForNow));
        }
        Ok(())
    }

    fn visit_directory(&mut self, listing: &mut FolderListing, name: String) {
        let hash = hash_path(&name);
        let exists = self.scanner.old_cache.cache.contains_key(&hash.key());
        if hash == self.this_hash {
            return;
        }
        let subfolder = CachedFolder { name, parent: Some(self.this_hash.clone()), object_heal_prob_div: self.folder.object_heal_prob_div };
        listing.abandoned.remove(&hash.key()); // h.Key() already accounted for.
        if !exists {
            listing.new.push(subfolder);
            return;
        }
        listing.existing.push(subfolder);
        self.scanner.update_cache.copy_with_children(&self.scanner.old_cache, &hash, Some(&self.this_hash));
    }

    /// The wait of the dynamic sleeper after an entry, when the scanner sleeps at all.
    fn sleeper_wait(&self) -> SleeperWait {
        if (self.scanner.we_sleep)() {
            return self.scanner.svc.timer(self.ctx);
        }
        Box::pin(async { None })
    }

    fn scanner_item(&self, rules: &PrefixRules, entry: &FolderEntry) -> ScannerItem {
        let scanner = &*self.scanner;
        let mut item = ScannerItem {
            path: path_join(&[&scanner.root, &entry.name]),
            bucket: entry.bucket.clone(),
            prefix: pathx::dir(&entry.prefix),
            object_name: pathx::base(&entry.name),
            debug: scanner.data_usage_scanner_debug,
            life_cycle: rules.life_cycle.clone(),
            replication: rules.replication.clone(),
            ..Default::default()
        };
        let probability_divisor = self.folder.object_heal_prob_div;
        item.heal.enabled = self.this_hash.mod_alt(scanner.old_cache.info.next_cycle / probability_divisor, scanner.heal_object_select / probability_divisor) && (scanner.should_heal)();
        item.heal.bitrot = scanner.scan_mode == admin_types::HEAL_DEEP_SCAN;
        item
    }

    /// Sizes an object of the folder into the entry.
    fn visit_object(&mut self, listing: &mut FolderListing, rules: &PrefixRules, entry: FolderEntry) -> Result<()> {
        let wait = self.sleeper_wait();
        // Get file size, ignore errors.
        let mut item = self.scanner_item(rules, &entry);
        let (size, error) = match (self.scanner.get_size)(item.clone()) {
            Ok(size) => (size, None),
            Err(error) => (SizeSummary::default(), Some(error)),
        };
        let is_ignored = error.as_ref().is_some_and(|error| s3lite_errkit::has(error, &StorageError::IgnoreFileContrib));
        if let Some(error) = error.as_ref()
            && !is_ignored
        {
            s3lite_rt::block_on(wait); // wait to proceed to next entry. (readDirFn's callback is synchronous)
            self.report_size_error(&entry.bucket, &item, error);
            return Ok(());
        }

        // successfully read means we have a valid object.
        listing.found_objects = true;
        // Remove filename i.e is the meta file to construct object name
        item.transform_meta_dir();

        // Object already accounted for, remove from heal map,
        // simply because getSize() function already heals the
        // object.
        listing.abandoned.remove(&path_join(&[&item.bucket, &item.object_path()]));

        if !is_ignored {
            self.into.add_sizes(&size);
            self.into.objects += 1;
        }
        s3lite_rt::block_on(wait); // wait to proceed to next entry. (readDirFn's callback is synchronous)
        Ok(())
    }

    fn report_size_error(&self, bucket: &str, item: &ScannerItem, error: &Error) {
        if s3lite_errkit::has(error, &StorageError::SkipFile) {
            return;
        }
        self.debug(format_args!("{} getSize \"{}/{}\" returned err: {}\n", self.log_prefix, bucket, item.object_path(), error));
    }

    /// Reports the folders with more subfolders than the scanner tolerates.
    fn report_many_folders(&self, listing: &FolderListing) {
        let total_folders = listing.total_folders();
        if total_folders <= self.scanner.svc.scanner.scanner_excess_folders.load(Ordering::SeqCst) as usize {
            return;
        }
        let prefix_name = format!("{}/", self.folder.name.trim_end_matches('/'));
        self.send_many_folders_event(&prefix_name, total_folders);
        self.audit_many_folders(prefix_name, total_folders);
    }

    fn send_many_folders_event(&self, prefix_name: &str, total_folders: usize) {
        let svc = self.scanner.svc;
        send_event_to(svc.app, EventArgs {
            event_name: event::PREFIX_MANY_FOLDERS,
            bucket_name: self.scanner.root.clone(),
            object: ObjectInfo { name: prefix_name.to_string(), size: total_folders as i64, ..Default::default() },
            user_agent: "Scanner".to_string(),
            host: svc.node.srv_host(),
            ..Default::default()
        });
    }

    fn audit_many_folders(&self, prefix_name: String, total_folders: usize) {
        audit_log_internal(
            self.scanner.svc.rt,
            &Ctx::default(),
            AuditLogOptions {
                event: "scanner:manyprefixes".to_string(),
                api_name: "Scanner".to_string(),
                bucket: self.scanner.root.clone(),
                object: prefix_name,
                tags: HashMap::from([("x-minio-prefixes-total".to_string(), total_folders.to_string())]),
                ..Default::default()
            },
        );
    }

    /// If we have many subfolders, compact ourself.
    fn compact_listing(&mut self, listing: &mut FolderListing) {
        let total_folders = listing.total_folders();
        let should_compact = self.scanner.new_cache.info.name != self.folder.name && total_folders >= DATA_SCANNER_COMPACT_AT_FOLDERS || total_folders >= DATA_SCANNER_FORCE_COMPACT_AT_FOLDERS;
        if self.into.compacted || !should_compact {
            return;
        }
        self.into.compacted = true;
        listing.new.append(&mut listing.existing);
        self.debug(format_args!("{} Preemptively compacting: {}, entries: {}\n", self.log_prefix, self.folder.name, total_folders));
    }

    /// Transfer existing
    fn transfer_existing(&mut self, existing: &[CachedFolder]) {
        if self.into.compacted {
            return;
        }
        for folder in existing {
            let hash = hash_path(&folder.name);
            self.scanner.update_cache.copy_with_children(&self.scanner.old_cache, &hash, folder.parent.as_ref());
        }
    }

    /// Scan new...
    async fn scan_new_folders(&mut self, folders: Vec<CachedFolder>) {
        for folder in folders {
            let hash = hash_path(&folder.name);
            self.register_new_folder(&hash);
            self.scan_subfolder(folder, "new").await;
            self.adopt_new_folder(&hash);
        }
    }

    /// Whether the update cache tracks this folder or an ancestor of it (as a compacted entry or as the root).
    fn update_cache_tracks_folder(&self) -> bool {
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
    fn register_new_folder(&mut self, hash: &DataUsageHash) {
        if self.into.compacted || self.update_cache_tracks_folder() {
            return;
        }
        // Add non-compacted empty entry.
        self.scanner.update_cache.replace_hashed(hash, Some(&self.this_hash), DataUsageEntry::default());
    }

    /// Add new folders if this is new and we don't have existing.
    fn adopt_new_folder(&mut self, hash: &DataUsageHash) {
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
    async fn scan_existing_folders(&mut self, folders: Vec<CachedFolder>) {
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
    fn transfer_unchanged(&mut self, folder: &mut CachedFolder) -> bool {
        let hash = hash_path(&folder.name);
        if self.into.compacted || !self.scanner.old_cache.is_compacted(&hash) {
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
    async fn scan_subfolder(&mut self, folder: CachedFolder, kind: &str) {
        (self.scanner.update_current_path)(&folder.name);
        let svc = self.scanner.svc;
        let stop_fn = svc.log_metric(ScannerMetricScanFolder, &[&self.scanner.root, &folder.name]);
        self.scan_child(folder).await;
        stop_fn(HashMap::from([("type".to_string(), kind.to_string())]));
    }

    /// Scans a subfolder into the entry (compacted) or into a scratch entry that becomes a child.
    async fn scan_child(&mut self, folder: CachedFolder) {
        if self.ctx.is_cancelled() {
            return;
        }
        let scanned = if self.into.compacted {
            self.scanner.scan_folder(self.ctx, folder.clone(), &mut *self.into).await.is_ok()
        } else {
            let mut scratch = DataUsageEntry { compacted: false, ..Default::default() };
            self.scanner.scan_folder(self.ctx, folder.clone(), &mut scratch).await.is_ok()
        };
        if !scanned || self.into.compacted {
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
    async fn heal_abandoned(&mut self, abandoned: DataUsageHashMap) {
        // If we are not heal scanning, return now.
        if abandoned.is_empty() || !(self.scanner.should_heal)() {
            return;
        }
        if self.scanner.disks.is_empty() || self.scanner.disks_quorum == 0 {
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

    async fn scan_healed_folder(&mut self, name: String) {
        let healed = CachedFolder { name, parent: Some(self.this_hash.clone()), object_heal_prob_div: 1 };
        let svc = self.scanner.svc;
        let stop_fn = svc.log_metric(ScannerMetricScanFolder, &[&self.scanner.root, &healed.name, "HEALED"]);
        self.scan_child(healed).await;
        stop_fn(HashMap::from([("type".to_string(), "healed".to_string())]));
    }

    /// Compact the folder when it only holds few objects or only objects.
    fn compact_folder(&mut self) {
        if self.into.compacted || self.scanner.new_cache.info.name == self.folder.name {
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

    fn is_compactable(&self, flat: &DataUsageEntry) -> bool {
        if (flat.objects as usize) < DATA_SCANNER_COMPACT_LEAST_OBJECT {
            return true;
        }
        // Compact if we only have objects as children...
        let cache = &self.scanner.new_cache.cache;
        self.into.children.iter().all(|child| cache.get(child).is_none_or(|existing| existing.children.is_empty() && existing.objects <= 1))
    }

    /// Replace if existed before.
    fn refresh_update_cache(&mut self) {
        if !self.scanner.update_cache.cache.contains_key(&self.this_hash.key()) {
            return;
        }
        if let Some(flat) = self.scanner.new_cache.size_recursive(&self.this_hash.key()) {
            self.scanner.update_cache.delete_recursive(&self.this_hash);
            self.scanner.update_cache.replace_hashed(&self.this_hash, self.folder.parent.as_ref(), flat);
        }
    }
}

/// Heals the folders and objects that the previous cycle knew and this one did not find.
struct AbandonedHealer {
    svc: ScannerService,
    root: String,
    verbose: bool,
    quorum: i32,
    log_prefix: String,
    update_current_path: Arc<dyn Fn(&str) + Send + Sync>,
    should_heal: Arc<dyn Fn() -> bool + Send + Sync>,
    we_sleep: Arc<dyn Fn() -> bool + Send + Sync>,
    sequence: Arc<HealSequence>,
    resolver: Arc<parking_lot::Mutex<MetadataResolutionParams>>,
}

impl AbandonedHealer {
    fn new(scanner: &FolderScanner, sequence: Arc<HealSequence>) -> Self {
        // How to resolve results.
        let resolver = MetadataResolutionParams {
            dir_quorum: scanner.disks_quorum as i32,
            obj_quorum: scanner.disks_quorum as i32,
            bucket: String::new(),
            strict: false,
            ..Default::default()
        };
        Self {
            svc: scanner.svc,
            root: scanner.root.clone(),
            verbose: scanner.data_usage_scanner_debug,
            quorum: scanner.disks_quorum as i32,
            log_prefix: color::green("healObjects:"),
            update_current_path: scanner.update_current_path.clone(),
            should_heal: scanner.should_heal.clone(),
            we_sleep: scanner.we_sleep.clone(),
            sequence,
            resolver: Arc::new(parking_lot::Mutex::new(resolver)),
        }
    }

    fn debug(&self, message: std::fmt::Arguments<'_>) {
        if self.verbose {
            console::debugf(&message.to_string());
        }
    }

    /// Lists the folder on the drives and heals what the drives disagree about. Returns whether an object was healed.
    async fn heal_folder(self: &Arc<Self>, ctx: &Ctx, disks: &[Arc<dyn StorageAPI>], key: &str) -> bool {
        let (bucket, prefix) = path2_bucket_object(key);
        let stop_fn = self.svc.scanner.scanner_metrics.time(ScannerMetricCheckMissing);
        (self.update_current_path)(key);
        self.prepare_bucket(&bucket).await;
        let heal = FolderHeal { healer: self.clone(), bucket, ctx: ctx.child(), found: Arc::new(AtomicBool::new(false)) };
        let listed = list_path_raw(&heal.ctx, heal.options(disks, prefix)).await;
        heal.ctx.cancel();

        stop_fn();
        if let Err(error) = &listed
            && !s3lite_errkit::has(error, &StorageError::FileNotFound)
        {
            self.debug(format_args!("{} checking returned value {error} ({error:?})\n", self.log_prefix));
        }
        heal.found.load(Ordering::SeqCst)
    }

    /// Bucket might be missing as well with abandoned children: make sure it is created first otherwise healing
    /// won't proceed for objects.
    async fn prepare_bucket(&self, bucket: &str) {
        if bucket != self.resolver.lock().bucket {
            // Go ignores the returned error here.
            let _ = self.sequence.queue_heal_task(HealSource { bucket: bucket.to_string(), ..Default::default() }, admin_types::HEAL_ITEM_BUCKET).await;
        }
        self.resolver.lock().bucket = bucket.to_string();
    }
}

/// The heal of one abandoned folder: the callbacks of the raw listing of it.
#[derive(Clone)]
struct FolderHeal {
    healer: Arc<AbandonedHealer>,
    bucket: String,
    ctx: Ctx,
    found: Arc<AtomicBool>,
}

impl FolderHeal {
    fn options(&self, disks: &[Arc<dyn StorageAPI>], prefix: String) -> ListPathRawOptions {
        let (agreed, partial, finished) = (self.clone(), self.clone(), self.clone());
        ListPathRawOptions {
            disks: disks.iter().cloned().map(Some).collect(),
            bucket: self.bucket.clone(),
            path: prefix,
            recursive: true,
            report_not_found: true,
            min_disks: self.healer.quorum,
            agreed: Some(Box::new(move |entry: MetaCacheEntry| -> futures::future::BoxFuture<'static, ()> { agreed.on_agreed(&entry) })),
            // Some disks have data for this.
            partial: Some(Box::new(move |entries: &mut MetaCacheEntries, _errs: &[Option<Error>]| -> futures::future::BoxFuture<'static, ()> { partial.on_partial(entries) })),
            // Too many disks failed.
            finished: Some(Box::new(move |errs: &[Option<Error>]| finished.on_finished(errs))),
            ..Default::default()
        }
    }

    fn on_agreed(&self, entry: &MetaCacheEntry) -> futures::future::BoxFuture<'static, ()> {
        (self.healer.update_current_path)(&entry.name);
        self.healer.debug(format_args!("{} got agreement: {}\n", self.healer.log_prefix, entry.name));
        Box::pin(std::future::ready(()))
    }

    fn on_finished(&self, errs: &[Option<Error>]) {
        self.healer.debug(format_args!("{} too many errors: {errs:?}\n", self.healer.log_prefix));
        self.ctx.cancel();
    }

    fn on_partial(&self, entries: &mut MetaCacheEntries) -> futures::future::BoxFuture<'static, ()> {
        if !(self.healer.should_heal)() {
            self.ctx.cancel();
            return Box::pin(std::future::ready(()));
        }
        let Some(entry) = self.resolve(entries) else {
            return Box::pin(std::future::ready(()));
        };
        let mut wait: SleeperWait = Box::pin(async { None });
        if (self.healer.we_sleep)() {
            // wait timer per object.
            wait = self.healer.svc.timer(&self.ctx);
        }
        let heal = self.clone();
        Box::pin(async move { heal.heal_entry(entry, wait).await })
    }

    fn resolve(&self, entries: &mut MetaCacheEntries) -> Option<MetaCacheEntry> {
        match entries.resolve(&mut self.healer.resolver.lock()) {
            (Some(entry), _) => Some(entry),
            // check if we can get one entry at least
            // proceed to heal nonetheless, since
            // this object might be dangling.
            _ => entries.first_found().0.cloned(),
        }
    }

    async fn heal_entry(&self, mut entry: MetaCacheEntry, wait: SleeperWait) {
        let svc = self.healer.svc;
        // defer wait()
        (self.healer.update_current_path)(&entry.name);
        let stop_fn = svc.log_metric(ScannerMetricHealAbandonedObject, &[&self.healer.root, &entry.name]);
        let mut custom: HashMap<String, String> = HashMap::new();
        self.heal_versions(&mut entry, &mut custom).await;
        stop_fn(custom);
        wait.await;
    }

    async fn heal_versions(&self, entry: &mut MetaCacheEntry, custom: &mut HashMap<String, String>) {
        self.healer.debug(format_args!("{} resolved to: {}, dir: {}\n", self.healer.log_prefix, entry.name, entry.is_dir()));
        if entry.is_dir() {
            return;
        }
        // We got an entry which we should be able to heal.
        let Ok(versions) = entry.all_file_info_versions(&self.bucket) else {
            self.heal_unreadable(&entry.name).await;
            return;
        };
        custom.insert("versions".to_string(), versions.versions.len().to_string());
        let (mut success_versions, mut fail_versions) = (0, 0);
        for version in versions.versions.iter() {
            if self.heal_version(&versions.name, version).await {
                success_versions += 1;
            } else {
                fail_versions += 1;
            }
        }
        custom.insert("success_versions".to_string(), success_versions.to_string());
        custom.insert("failed_versions".to_string(), fail_versions.to_string());
    }

    async fn queue_object(&self, object: &str, version_id: &str) -> Result<()> {
        let source = HealSource { bucket: self.bucket.clone(), object: object.to_string(), version_id: version_id.to_string(), ..Default::default() };
        self.healer.sequence.queue_heal_task(source, admin_types::HEAL_ITEM_OBJECT).await
    }

    fn note_outcome(&self, outcome: &Result<()>) {
        self.found.store(self.found.load(Ordering::SeqCst) || outcome.is_ok(), Ordering::SeqCst);
    }

    /// Heals an object whose versions cannot be read from the entry.
    async fn heal_unreadable(&self, object: &str) {
        let outcome = self.queue_object(object, "").await;
        if let Err(error) = &outcome
            && !is_err_object_not_found(error)
            && !is_err_version_not_found(error)
        {
            scanner_log_if(&self.ctx, &error, &[]);
        }
        self.note_outcome(&outcome);
    }

    /// Heals one version of an object. Returns whether it succeeded.
    async fn heal_version(&self, object: &str, version: &FileInfo) -> bool {
        let stop_fn = self.healer.svc.scanner.scanner_metrics.time_size(ScannerMetricHealAbandonedVersion);
        let outcome = self.queue_object(object, &version.version_id).await;
        stop_fn(version.size as i32);
        if let Err(error) = &outcome
            && !is_err_object_not_found(error)
            && !is_err_version_not_found(error)
        {
            scanner_log_if(&self.ctx, anyhow!("{}, Object {}/{}/{}", error, self.bucket, object, version.version_id), &[]);
        }
        self.note_outcome(&outcome);
        outcome.is_ok()
    }
}
