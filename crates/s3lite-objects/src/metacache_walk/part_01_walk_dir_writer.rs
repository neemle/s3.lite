use s3lite_kernel::domain::kernel::pathjoin::has_suffix_byte;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_kernel::domain::kernel::once;
use s3lite_kernel::domain::kernel::objnames::is_dir_object;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::{StorageAPI, StoragePath};
use s3lite_service_core::cmd::done;
use s3lite_service_core::cmd::hub_ports::RemoteTargetLocks;
use s3lite_types::reloc::xl_consts::XL_STORAGE_FORMAT_FILE;
use s3lite_xl_storage::cmd::list_entries;
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use anyhow::Error;
use s3lite_kernel::domain::kernel::objnames::GLOBAL_DIR_SUFFIX;
use crate::cmd::GLOBAL_DIR_SUFFIX_WITH_SLASH;
use std::collections::HashSet;
use s3lite_metacache::cmd::MetaCacheEntry;
use anyhow::Result;
use s3lite_kernel::domain::kernel::objnames::SLASH_PATH_SEPARATOR;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR_CHAR;
use s3lite_types::cmd::StorageError;
use s3lite_types::cmd::XL_STORAGE_FORMAT_FILE_V1;
use s3lite_xl_storage::cmd::XlStorage;
use anyhow::anyhow;
use crate::cmd::context_canceled;
use s3lite_kernel::domain::kernel::objnames::decode_dir_object;
use s3lite_xl_storage::cmd::disk_health_check_ok;
use s3lite_kernel::domain::kernel::objnames::has_suffix;
use crate::cmd::internal_log_if;
use crate::cmd::internal_log_once_if;
use s3lite_xl_storage::cmd::is_dir_empty;
use s3lite_types::cmd::is_indexed_meta_v2;
use s3lite_types::cmd::is_sys_err_is_dir;
use s3lite_xl_storage::cmd::lstat;
use s3lite_types::cmd::os_is_not_exist;
use s3lite_ctx::Ctx;
use s3lite_kernel::internal::ioutil as xioutil;
use futures::future::BoxFuture;
use std::ops::ControlFlow;
use tokio::sync::mpsc::Sender;

 // Go stdlib errors: Is
 // io.EOF / io.ErrUnexpectedEOF






// WalkDirWriter (a boxed AsyncWrite) moved to s3lite-metacache with the stream writer that consumes it.

//go:generate msgp -file $GOFILE

pub use s3lite_types::reloc::erasure::WalkDirOptions;

// supported FS for Nlink optimization in readdir.
pub const XFS: &str = "XFS";
pub const EXT4: &str = "EXT4";

pub fn walk_ctx_err(ctx: &Ctx) -> Error {
    anyhow::Error::from(ctx.err().unwrap_or(s3lite_ctx::CtxError::Canceled))
}

// The walk of one directory level: where it is, the entry to start from inside it, and the names that are directory
// objects (stored as `name__XLDIR__/`).
struct DirectoryListing {
    current: String,
    forward: String,
    dir_objects: HashSet<String>,
}

impl DirectoryListing {
    fn new(current: &str, forward: String) -> Self {
        // Avoid a bunch of cleanup when joining.
        Self { current: current.trim_matches('/').to_string(), forward, dir_objects: HashSet::new() }
    }

    // What a listed directory name is kept as: a directory object without its suffix, else the name without the
    // slash (we do not know yet whether it is a folder or an object).
    fn directory_entry(&mut self, entry: String) -> String {
        if let Some(object) = entry.strip_suffix(GLOBAL_DIR_SUFFIX_WITH_SLASH) {
            // Add without extension so it is sorted correctly.
            let object_dir = object.to_string() + SLASH_PATH_SEPARATOR;
            self.dir_objects.insert(object_dir.clone());
            return object_dir;
        }
        entry[..entry.len() - 1].to_string()
    }

    // Conservative forwarding. Entries may be either objects or prefixes.
    fn trim_forwarded(&self, entries: &mut Vec<String>) {
        if self.forward.is_empty() {
            return;
        }
        // The first name that is not before the marker; an emptied name (one that the walk dropped) is a prefix of any marker.
        let first = entries.iter().position(|entry| *entry >= self.forward || self.forward.starts_with(entry.as_str())).unwrap_or(0);
        entries.drain(..first);
    }
}

// The name an object found at the root of a listing is reported under.
fn root_object_name(current: &str, entry: &str, file_name: &str) -> String {
    let name = entry.strip_suffix(file_name).unwrap_or(entry);
    let name = name.strip_suffix(SLASH_SEPARATOR).unwrap_or(name);
    path_join(&[current, name])
}

// walkDirState holds the variables captured by the closures (objReturned, send, scanDir) in Go's xlStorage.WalkDir.
pub struct WalkDirState<'a> {
    storage: &'a XlStorage,
    ctx: &'a Ctx,
    options: &'a WalkDirOptions,
    out: Sender<MetaCacheEntry>,
    objects_returned: usize,
    prefix: String,
    legacy: bool,
    legacy_fs: bool,
    volume_dir: String,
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
            legacy_fs: storage.fs_type != XFS && storage.fs_type != EXT4,
            volume_dir,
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

    async fn send_base_dir_object(&mut self) -> Result<()> {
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

    fn limit_reached(&self) -> bool {
        self.options.limit > 0 && self.objects_returned >= self.options.limit as usize
    }

    // `Some(result)` when the walk has to end now: the context is done (an error) or the limit is reached (success).
    fn stop_reason(&self) -> Option<Result<()>> {
        if context_canceled(self.ctx) {
            return Some(Err(walk_ctx_err(self.ctx)));
        }
        self.limit_reached().then_some(Ok(()))
    }

    fn count_returned(&mut self, metadata: &[u8]) {
        if self.options.limit <= 0 {
            return;
        }
        if let Ok((Some(versions), _)) = is_indexed_meta_v2(metadata)
            && !versions.all_hidden(true) {
                self.objects_returned += 1;
            }
    }

    async fn out_send(&self, entry: MetaCacheEntry) -> Result<()> {
        tokio::select! {
            _ = self.ctx.cancelled() => {
                Err(walk_ctx_err(self.ctx))
            }
            sent = self.out.send(entry) => {
                // TODO(port): Go would block until ctx is done when the reader is gone.
                sent.map_err(|_| anyhow!("metacache stream closed"))
            }
        }
    }

    async fn send(&mut self, entry: MetaCacheEntry) -> Result<()> {
        self.count_returned(&entry.metadata);
        self.out_send(entry).await
    }

    // The xl.meta of an object directory, read under the drive's concurrent-read limit.
    async fn read_xl_meta(&self, path: String) -> Result<Vec<u8>> {
        let guard = match &self.storage.walk_read_mu {
            Some(mutex) => Some(mutex.lock().await),
            None => None,
        };
        let result = self.storage.read_metadata(self.ctx, &path).await;
        drop(guard);
        disk_health_check_ok(self.ctx, result.as_ref().err());
        result
    }

    fn read_legacy_meta(&self, path: &str) -> Result<Vec<u8>> {
        let result = xioutil::read_file(path);
        disk_health_check_ok(self.ctx, result.as_ref().err());
        result
    }

    fn scan_dir(&mut self, current: String) -> BoxFuture<'_, Result<()>> {
        Box::pin(self.scan_directory(current))
    }

    async fn scan_directory(&mut self, current: String) -> Result<()> {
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
    fn forward_component(&self, current: &str) -> String {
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
    async fn list_entries(&self, current: &str) -> ControlFlow<Result<()>, Vec<String>> {
        let guard = match &self.storage.walk_mu {
            Some(mutex) => Some(mutex.lock().await),
            None => None,
        };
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

    fn listing_failure(&self, err: &Error, current: &str) -> Result<()> {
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
    async fn classify_entries(&mut self, listing: &mut DirectoryListing, entries: Vec<String>) -> ControlFlow<Result<()>, Vec<String>> {
        let mut kept: Vec<String> = Vec::with_capacity(entries.len());
        for entry in entries {
            kept.push(self.classify_entry(listing, entry).await?);
        }
        ControlFlow::Continue(kept)
    }

    // What a listed name is replaced by in the listing (an empty name is dropped, the sort still sees it), or the
    // end of the walk when the entry is an object found at the root.
    async fn classify_entry(&mut self, listing: &mut DirectoryListing, entry: String) -> ControlFlow<Result<()>, String> {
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
        // Do not retain the file.
        if context_canceled(self.ctx) {
            return ControlFlow::Break(Err(walk_ctx_err(self.ctx)));
        }
        // If root was an object return it as such.
        match self.send_root_object(&listing.current, &entry).await {
            Some(done) => ControlFlow::Break(done),
            None => ControlFlow::Continue(String::new()),
        }
    }

    // Sends the object a listed file name stands for (the file is the object's metadata), if it is one.
    async fn send_root_object(&mut self, current: &str, entry: &str) -> Option<Result<()>> {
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

    async fn send_root_xl_meta(&mut self, current: &str, entry: &str) -> Option<Result<()>> {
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

    async fn send_root_legacy_meta(&mut self, current: &str, entry: &str) -> Option<Result<()>> {
        let read = self.read_legacy_meta(&path_join(&[&self.volume_dir, current, entry]));
        let metadata = read.inspect_err(|err| self.log_unless_truncated(err, false)).ok()?;
        let name = root_object_name(current, entry, XL_STORAGE_FORMAT_FILE_V1);
        Some(self.send(MetaCacheEntry { name, metadata, ..Default::default() }).await)
    }

    // A metadata file that could not be read is skipped; one that vanished or was cut short is not worth a log line.
    fn log_unless_truncated(&self, err: &Error, once: bool) {
        if s3lite_errkit::is_end_or_truncated(err) {
            return;
        }
        if once {
            internal_log_once_if(self.ctx, Some(err), "metacache-walk-read-metadata", &[]);
        } else {
            internal_log_if(self.ctx, Some(err), &[]);
        }
    }

    // One sorted name of a listing: finishes the directories queued before it, then sends it as an object or queues
    // it as a directory.
    async fn process_entry(&mut self, listing: &DirectoryListing, directory_stack: &mut Vec<String>, entry: &str) -> Result<()> {
        let name = path_join(&[&listing.current, entry]);
        self.finish_directories_before(directory_stack, &name).await?;

        // All objects will be returned as directories, there has been no object check yet.
        // Check it by attempting to read metadata.
        let is_dir_object = listing.dir_objects.contains(entry);
        let mut meta = MetaCacheEntry { name, ..Default::default() };
        if is_dir_object {
            meta.name = meta.name[..meta.name.len() - 1].to_string() + GLOBAL_DIR_SUFFIX_WITH_SLASH;
        }
        match self.read_xl_meta(path_join(&[&self.volume_dir, &meta.name, XL_STORAGE_FORMAT_FILE])).await {
            Ok(metadata) => {
                meta.metadata = metadata;
                // It was an object
                if is_dir_object {
                    meta.name = meta.name.strip_suffix(GLOBAL_DIR_SUFFIX_WITH_SLASH).unwrap_or(&meta.name).to_string() + SLASH_PATH_SEPARATOR;
                }
                self.send(meta).await
            }
            Err(err) if os_is_not_exist(&err) || is_sys_err_is_dir(&err) => self.send_legacy_or_queue(directory_stack, meta, is_dir_object).await,
            // Not a directory, or an unreadable one: skip.
            Err(_) => Ok(()),
        }
    }

    async fn send_legacy_or_queue(&mut self, directory_stack: &mut Vec<String>, mut meta: MetaCacheEntry, is_dir_object: bool) -> Result<()> {
        if self.legacy
            && let Ok(metadata) = self.read_legacy_meta(&path_join(&[&self.volume_dir, &meta.name, XL_STORAGE_FORMAT_FILE_V1])) {
                meta.metadata = metadata;
                // It was an object
                return self.send(meta).await;
            }

        // NOT an object, append to stack (with slash)
        // If dirObject, but no metadata (which is unexpected) we skip it.
        // TODO(compile): needs isDirEmpty on non-unix (see requests.txt)
        if !is_dir_object && !is_dir_empty(&*self.storage.host, &path_join(&[&self.volume_dir, &meta.name]), self.legacy_fs) {
            directory_stack.push(meta.name + SLASH_PATH_SEPARATOR);
        }
        Ok(())
    }

    // Sends a directory entry, and scans the folder (in sort order where we are) when the walk is recursive; the
    // scan's own error is handed back for the caller to judge.
    async fn visit_directory(&mut self, directory: String) -> Result<Option<Error>> {
        self.out_send(MetaCacheEntry { name: directory.clone(), ..Default::default() }).await?;
        if self.options.recursive {
            return Ok(self.scan_dir(directory).await.err());
        }
        Ok(None)
    }

    // If directory entry on stack before this name, pop it now.
    async fn finish_directories_before(&mut self, directory_stack: &mut Vec<String>, name: &str) -> Result<()> {
        while let Some(directory) = directory_stack.last().filter(|top| top.as_str() < name).cloned() {
            self.visit_directory_logging_scan_error(directory).await?;
            directory_stack.pop();
        }
        Ok(())
    }

    // Visits a directory; an error of its scan is logged, except a canceled context which ends the walk.
    async fn visit_directory_logging_scan_error(&mut self, directory: String) -> Result<()> {
        let Some(err) = self.visit_directory(directory).await? else {
            return Ok(());
        };
        if s3lite_ctx::is_canceled(&err) {
            return Err(err);
        }
        internal_log_if(self.ctx, Some(&err), &[]);
        Ok(())
    }

    // If directory entry left on stack, pop it now.
    async fn flush_directories(&mut self, directory_stack: &mut Vec<String>) -> Result<()> {
        while let Some(directory) = directory_stack.last().cloned() {
            if self.limit_reached() {
                return Ok(());
            }
            if context_canceled(self.ctx) {
                return Err(walk_ctx_err(self.ctx));
            }
            let scan_error = self.visit_directory(directory).await?;
            internal_log_if(self.ctx, scan_error.as_ref(), &[]);
            directory_stack.pop();
        }
        Ok(())
    }
}
