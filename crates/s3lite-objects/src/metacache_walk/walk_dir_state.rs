use crate::*;
use s3lite_kernel::internal::ioutil as xioutil;
use s3lite_kernel::domain::kernel::pathjoin::{has_suffix_byte, path_join};
use anyhow::{Error, Result, anyhow};
use s3lite_kernel::domain::kernel::objnames::{
    GLOBAL_DIR_SUFFIX, SLASH_SEPARATOR, SLASH_SEPARATOR_CHAR,
    decode_dir_object, has_suffix,
};
use crate::cmd::{context_canceled, internal_log_once_if};
use s3lite_metacache::cmd::MetaCacheEntry;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_types::cmd::{StorageError, XL_STORAGE_FORMAT_FILE_V1, XlMetaSettings};
use s3lite_v1_meta::drive_format;
use s3lite_xl_storage::cmd::{XlStorage, disk_health_check_ok, lstat};
use s3lite_ctx::Ctx;
use futures::future::BoxFuture;
use std::collections::HashSet;
use std::ops::ControlFlow;
use tokio::sync::mpsc::Sender;
use s3lite_types::reloc::erasure::WalkDirOptions;
use crate::metacache_walk::constants::{EXT4, XFS};
use crate::metacache_walk::walk_ctx::{root_object_name, walk_ctx_err};
use crate::metacache_walk::directory_listing::DirectoryListing;

// Whether a filesystem needs the legacy names of a listing: only the two that store a name exactly as it was
// given (the ones the nlink readdir optimisation is used on) do not.
pub(super) fn legacy_fs_of(fs_type: &str) -> bool {
    fs_type != XFS && fs_type != EXT4
}

// walkDirState holds the variables captured by the closures (objReturned, send, scanDir) in xlStorage.WalkDir.
pub struct WalkDirState<'a> {
    pub(super) storage: &'a XlStorage,
    pub(super) ctx: &'a Ctx,
    pub(super) options: &'a WalkDirOptions,
    pub(super) out: Sender<MetaCacheEntry>,
    pub(super) objects_returned: usize,
    pub(super) prefix: String,
    pub(super) legacy: bool,
    pub(super) legacy_fs: bool,
    pub(super) volume_dir: String,
    /// Directories that a look below a prefix has already found to hold a key.
    pub(super) holds_keys: HashSet<String>,
}

impl<'a> WalkDirState<'a> {
pub fn new(storage: &'a XlStorage, ctx: &'a Ctx, options: &'a WalkDirOptions, out: Sender<MetaCacheEntry>, volume_dir: String) -> Self {
        Self {
            storage,
            ctx,
            options,
            out,
            objects_returned: 0,
            prefix: options.filter_prefix.clone(),
            legacy: storage.r_lock().format_legacy,
            legacy_fs: legacy_fs_of(&storage.fs_type),
            volume_dir,
            holds_keys: HashSet::new(),
        }
    }

// The whole walk: a directory object named by the base directory first, then the listing below it.
    pub async fn walk(mut self) -> Result<()> {
        // Fast exit track to check if we are listing an object with
        // a trailing slash, this will avoid to list the object content.
        let base_dir = self.options.base_dir.clone();
        if has_suffix(&base_dir, SLASH_SEPARATOR) {
            self.send_base_dir_object().await?;
        }

        // Stream output.
        self.scan_dir(base_dir).await
    }

pub(super) async fn send_base_dir_object(&mut self) -> Result<()> {
        let base_dir = self.options.base_dir.clone();
        let object_dir = base_dir[..base_dir.len() - 1].to_string() + GLOBAL_DIR_SUFFIX;
        let read = self.storage.read_metadata(self.ctx, &path_join(&[&self.volume_dir, &object_dir, XL_STORAGE_FORMAT_FILE])).await;
        disk_health_check_ok(self.ctx, read.as_ref().err());
        match read {
            // if baseDir is already a directory object, consider it
            // as part of the list call, this is AWS S3 specific
            // behavior.
            Ok(metadata) => self.send(MetaCacheEntry { name: base_dir, metadata, ..Default::default() }).await,
            Err(_) => {
                let stat = lstat(&*self.storage.host, &path_join(&[&self.volume_dir, &base_dir, XL_STORAGE_FORMAT_FILE]));
                match stat {
                    Ok(stat) if stat.is_file() => Err(anyhow::Error::new(StorageError::FileNotFound)),
                    _ => Ok(()),
                }
            }
        }
    }

pub(super) fn limit_reached(&self) -> bool {
        self.options.limit > 0 && self.objects_returned >= self.options.limit as usize
    }

// `Some(result)` when the walk has to end now: the context is done (an error) or the limit is reached (success).
    pub(super) fn stop_reason(&self) -> Option<Result<()>> {
        if context_canceled(self.ctx) {
            return Some(Err(walk_ctx_err(self.ctx)));
        }
        self.limit_reached().then_some(Ok(()))
    }

pub(super) fn count_returned(&mut self, metadata: &[u8]) {
        if self.options.limit <= 0 {
            return;
        }
        if drive_format(XlMetaSettings::default()).shows_in_listing(metadata) {
            self.objects_returned += 1;
        }
    }

pub(super) async fn out_send(&self, entry: MetaCacheEntry) -> Result<()> {
        tokio::select! {
            _ = self.ctx.cancelled() => {
                Err(walk_ctx_err(self.ctx))
            }
            sent = self.out.send(entry) => {
                sent.map_err(|_| anyhow!("metacache stream closed"))
            }
        }
    }

pub(super) async fn send(&mut self, entry: MetaCacheEntry) -> Result<()> {
        self.count_returned(&entry.metadata);
        self.out_send(entry).await
    }

// The xl.meta of an object directory, read under the drive's concurrent-read limit.
    pub(super) async fn read_xl_meta(&self, path: String) -> Result<Vec<u8>> {
        let guard = futures::future::OptionFuture::from(self.storage.walk_read_mu.as_ref().map(|mutex| mutex.lock())).await;
        let result = self.storage.read_metadata(self.ctx, &path).await;
        drop(guard);
        disk_health_check_ok(self.ctx, result.as_ref().err());
        result
    }

pub(super) fn read_legacy_meta(&self, path: &str) -> Result<Vec<u8>> {
        let result = xioutil::read_file(path);
        disk_health_check_ok(self.ctx, result.as_ref().err());
        result
    }

pub(super) fn scan_dir(&mut self, current: String) -> BoxFuture<'_, Result<()>> {
        Box::pin(self.scan_directory(current))
    }

pub(super) async fn scan_directory(&mut self, current: String) -> Result<()> {
        if let Some(done) = self.stop_reason() {
            return done;
        }
        // Skip forward, if requested...
        let forward = self.forward_component(&current);
        let entries = match self.list_entries(&current).await {
            ControlFlow::Break(done) => return done,
            ControlFlow::Continue(entries) => entries,
        };
        let mut listing = DirectoryListing::new(&current, forward);
        let mut kept = match self.classify_entries(&mut listing, entries).await {
            ControlFlow::Break(done) => return done,
            ControlFlow::Continue(kept) => kept,
        };

        // Process in sort order.
        kept.sort();
        self.prefix = String::new(); // Remove prefix after first level as we have already filtered the list.
        listing.trim_forwarded(&mut kept);

        let mut directory_stack: Vec<String> = Vec::with_capacity(5);
        for entry in &kept {
            if let Some(done) = self.stop_reason() {
                return done;
            }
            if !entry.is_empty() {
                self.process_entry(&listing, &mut directory_stack, entry).await?;
            }
        }
        self.flush_directories(&mut directory_stack).await
    }

// The first path component to start from inside `current`, from the forward-to marker.
    pub(super) fn forward_component(&self, current: &str) -> String {
        let forward_to = &self.options.forward_to;
        if forward_to.is_empty() || !forward_to.starts_with(current) {
            return String::new();
        }
        let mut forward = forward_to[current.len()..].to_string();
        // Trim further directories and trailing slash.
        if let Some(index) = forward.find('/')
            && index > 0 {
                forward.truncate(index);
            }
        forward
    }

// The names of a directory, or the end of the walk (the outcome to return) when it cannot be listed or is empty.
    pub(super) async fn list_entries(&self, current: &str) -> ControlFlow<Result<()>, Vec<String>> {
        let guard = futures::future::OptionFuture::from(self.storage.walk_mu.as_ref().map(|mutex| mutex.lock())).await;
        let listed = self.storage.list_dir(self.ctx, "", &StoragePath::new(self.options.bucket.as_str(), current), -1).await;
        drop(guard);
        match listed {
            Err(err) => ControlFlow::Break(self.listing_failure(&err, current)),
            Ok(entries) => {
                disk_health_check_ok(self.ctx, None);
                if entries.is_empty() { ControlFlow::Break(Ok(())) } else { ControlFlow::Continue(entries) }
            }
        }
    }

pub(super) fn listing_failure(&self, err: &Error, current: &str) -> Result<()> {
        // Folder could have gone away in-between
        let not_found = s3lite_errkit::has(err, &StorageError::FileNotFound);
        if !s3lite_errkit::has(err, &StorageError::VolumeNotFound) && !not_found {
            internal_log_once_if(self.ctx, Some(err), "metacache-walk-scan-dir", &[]);
        }
        let failure: Option<Error> = (self.options.report_not_found && not_found && current == self.options.base_dir).then(|| anyhow::Error::new(StorageError::FileNotFound));
        disk_health_check_ok(self.ctx, failure.as_ref());
        failure.map_or(Ok(()), Err)
    }

// The listing with every name replaced by what it is kept as (see `classify_entry`), or the end of the walk.
    pub(super) async fn classify_entries(&mut self, listing: &mut DirectoryListing, entries: Vec<String>) -> ControlFlow<Result<()>, Vec<String>> {
        let mut kept: Vec<String> = Vec::with_capacity(entries.len());
        for entry in entries {
            kept.push(self.classify_entry(listing, entry).await?);
        }
        ControlFlow::Continue(kept)
    }

// What a listed name is replaced by in the listing (an empty name is dropped, the sort still sees it), or the
    // end of the walk when the entry is an object found at the root.
    pub(super) async fn classify_entry(&mut self, listing: &mut DirectoryListing, entry: String) -> ControlFlow<Result<()>, String> {
        if let Some(done) = self.stop_reason() {
            return ControlFlow::Break(done);
        }
        // Do not retain the file, since it doesn't match the prefix or is lexically smaller than 'forward'.
        if (!self.prefix.is_empty() && !entry.starts_with(&self.prefix)) || (!listing.forward.is_empty() && entry < listing.forward) {
            return ControlFlow::Continue(String::new());
        }
        if has_suffix_byte(&entry, SLASH_SEPARATOR_CHAR) {
            return ControlFlow::Continue(listing.directory_entry(entry));
        }
        // If root was an object return it as such.
        match self.send_root_object(&listing.current, &entry).await {
            Some(done) => ControlFlow::Break(done),
            None => ControlFlow::Continue(String::new()),
        }
    }

// Sends the object a listed file name stands for (the file is the object's metadata), if it is one.
    pub(super) async fn send_root_object(&mut self, current: &str, entry: &str) -> Option<Result<()>> {
        if has_suffix(entry, XL_STORAGE_FORMAT_FILE) {
            return self.send_root_xl_meta(current, entry).await;
        }
        // Check legacy.
        if has_suffix(entry, XL_STORAGE_FORMAT_FILE_V1) && self.legacy {
            return self.send_root_legacy_meta(current, entry).await;
        }
        // Skip all other files.
        None
    }

pub(super) async fn send_root_xl_meta(&mut self, current: &str, entry: &str) -> Option<Result<()>> {
        let read = self.read_xl_meta(path_join(&[&self.volume_dir, current, entry])).await;
        let metadata = read
            // It is totally possible that xl.meta was overwritten
            // while being concurrently listed at the same time in
            // such scenarios the 'xl.meta' might get truncated
            .inspect_err(|err| self.log_unless_truncated(err, true))
            .ok()?;
        let name = decode_dir_object(&root_object_name(current, entry, XL_STORAGE_FORMAT_FILE));
        Some(self.send(MetaCacheEntry { name, metadata, ..Default::default() }).await)
    }

pub(super) async fn send_root_legacy_meta(&mut self, current: &str, entry: &str) -> Option<Result<()>> {
        let read = self.read_legacy_meta(&path_join(&[&self.volume_dir, current, entry]));
        let metadata = read.inspect_err(|err| self.log_unless_truncated(err, false)).ok()?;
        let name = root_object_name(current, entry, XL_STORAGE_FORMAT_FILE_V1);
        Some(self.send(MetaCacheEntry { name, metadata, ..Default::default() }).await)
    }
}
