use s3lite_admin_types as admin_types;
use std::sync::Arc;
use crate::cmd::{
    AuditLogOptions, CachedFolder,
    DATA_SCANNER_COMPACT_AT_CHILDREN, DATA_SCANNER_COMPACT_AT_FOLDERS, DATA_SCANNER_SLEEP_PER_FOLDER, EventArgs, FolderScanner, ScannerItem, SleeperWait, audit_log_internal,
    send_event_to,
};
use s3lite_types::reloc::usage_cache::{
    DATA_SCANNER_FORCE_COMPACT_AT_FOLDERS,
    DataUsageEntry, DataUsageHash, ReplicationConfig, SizeSummary, hash_path,
};
use s3lite_types::cmd::{
    ObjectInfo, StorageError,
};
use std::collections::HashMap;
use anyhow::{Error, Result, anyhow};
use std::sync::atomic::Ordering;
use s3lite_ctx::Ctx;
use s3lite_xl_storage::cmd::read_dir_fn;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_sysio::fsmode::FileMode;
use s3lite_kernel::domain::kernel::bucketname::is_reserved_or_invalid_bucket;
use s3lite_kernel::domain::kernel::objnames::{path2_bucket_object_with_base_path, path_clean};
use s3lite_kernel::domain::kernel::{color, pathx};
use crate::internal::event;
use s3lite_config::pkg::console;
use crate::data_scanner::prefix_rules::PrefixRules;
use crate::data_scanner::folder_entry::FolderEntry;
use crate::data_scanner::folder_listing::FolderListing;

#[cfg(test)]
#[path = "folder_scan_edges_tests.rs"]
mod folder_scan_edges_tests;

/// One scan of a folder: lists it, sizes its objects, scans the subfolders and compacts the result.
pub(super) struct FolderScan<'a> {
    pub(super) scanner: &'a mut FolderScanner,
    pub(super) ctx: &'a Ctx,
    pub(super) folder: CachedFolder,
    pub(super) into: &'a mut DataUsageEntry,
    pub(super) this_hash: DataUsageHash,
    pub(super) log_prefix: String,
}

impl<'a> FolderScan<'a> {
pub(super) fn new(scanner: &'a mut FolderScanner, ctx: &'a Ctx, folder: CachedFolder, into: &'a mut DataUsageEntry) -> Self {
        let this_hash = hash_path(&folder.name);
        Self { scanner, ctx, folder, into, this_hash, log_prefix: color::green("folder-scanner:") }
    }

pub(super) async fn run(mut self) -> Result<()> {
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

pub(super) fn debug(&self, message: std::fmt::Arguments<'_>) {
        if self.scanner.data_usage_scanner_debug {
            console::debugf(&message.to_string());
        }
    }

/// Lists the folder, then scans the subfolders and heals what vanished.
    pub(super) async fn scan_entries(&mut self) -> Result<()> {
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
    pub(super) fn prefix_rules(&self) -> PrefixRules {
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
    pub(super) fn read_folder(&mut self, rules: &PrefixRules) -> Result<FolderListing> {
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

pub(super) fn visit_entry(&mut self, listing: &mut FolderListing, rules: &PrefixRules, entry_name: String, file_mode: FileMode) -> Result<()> {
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
    pub(super) fn check_bucket(&self, bucket: &str, entry_name: &str) -> Result<()> {
        // The name is below the folder, which is a bucket or below one, so its first element is not empty.
        if is_reserved_or_invalid_bucket(bucket, false, &self.scanner.svc.node.sys_dirs()) {
            self.debug(format_args!("{} invalid bucket: {bucket}, entry: {entry_name}\n", self.log_prefix));
            return Err(anyhow::Error::new(StorageError::DoneForNow));
        }
        Ok(())
    }

pub(super) fn visit_directory(&mut self, listing: &mut FolderListing, name: String) {
        let hash = hash_path(&name);
        let exists = self.scanner.old_cache.cache.contains_key(&hash.key());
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
    pub(super) fn sleeper_wait(&self) -> SleeperWait {
        if (self.scanner.we_sleep)() {
            return self.scanner.svc.timer(self.ctx);
        }
        Box::pin(async { None })
    }

pub(super) fn scanner_item(&self, rules: &PrefixRules, entry: &FolderEntry) -> ScannerItem {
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
    pub(super) fn visit_object(&mut self, listing: &mut FolderListing, rules: &PrefixRules, entry: FolderEntry) -> Result<()> {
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

pub(super) fn report_size_error(&self, bucket: &str, item: &ScannerItem, error: &Error) {
        if s3lite_errkit::has(error, &StorageError::SkipFile) {
            return;
        }
        self.debug(format_args!("{} getSize \"{}/{}\" returned err: {}\n", self.log_prefix, bucket, item.object_path(), error));
    }

/// Reports the folders with more subfolders than the scanner tolerates.
    pub(super) fn report_many_folders(&self, listing: &FolderListing) {
        let total_folders = listing.total_folders();
        if total_folders <= self.scanner.svc.scanner.scanner_excess_folders.load(Ordering::SeqCst) as usize {
            return;
        }
        let prefix_name = format!("{}/", self.folder.name.trim_end_matches('/'));
        self.send_many_folders_event(&prefix_name, total_folders);
        self.audit_many_folders(prefix_name, total_folders);
    }

pub(super) fn send_many_folders_event(&self, prefix_name: &str, total_folders: usize) {
        let svc = self.scanner.svc;
        let (bucket_name, prefix) = path2_bucket_object_with_base_path(&self.scanner.root, prefix_name);
        send_event_to(svc.app, EventArgs {
            event_name: event::PREFIX_MANY_FOLDERS,
            bucket_name,
            object: ObjectInfo { name: prefix, size: total_folders as i64, ..Default::default() },
            user_agent: "Scanner".to_string(),
            host: svc.node.srv_host(),
            ..Default::default()
        });
    }

pub(super) fn audit_many_folders(&self, prefix_name: String, total_folders: usize) {
        audit_log_internal(
            self.scanner.svc.rt,
            &Ctx::default(),
            AuditLogOptions {
                event: "scanner:manyprefixes".to_string(),
                api_name: "Scanner".to_string(),
                bucket: self.scanner.root.clone(),
                object: prefix_name,
                tags: HashMap::from([(s3lite_http::internal::http::SRV_PREFIXES_TOTAL.get().to_string(), total_folders.to_string())]),
                ..Default::default()
            },
        );
    }

/// If we have many subfolders, compact ourself.
    pub(super) fn compact_listing(&mut self, listing: &mut FolderListing) {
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
    pub(super) fn transfer_existing(&mut self, existing: &[CachedFolder]) {
        if self.into.compacted {
            return;
        }
        for folder in existing {
            let hash = hash_path(&folder.name);
            self.scanner.update_cache.copy_with_children(&self.scanner.old_cache, &hash, folder.parent.as_ref());
        }
    }
}
