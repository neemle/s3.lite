use crate::*;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use anyhow::{Error, Result};
use s3lite_kernel::domain::kernel::objnames::SLASH_PATH_SEPARATOR;
use crate::cmd::{GLOBAL_DIR_SUFFIX_WITH_SLASH, context_canceled, internal_log_if, internal_log_once_if};
use s3lite_metacache::cmd::MetaCacheEntry;
use s3lite_types::cmd::{
    XL_STORAGE_FORMAT_FILE_V1, is_sys_err_is_dir,
    os_is_not_exist,
};
use s3lite_xl_storage::cmd::{holds_only_left_over_data, is_dir_empty};
use crate::metacache_walk::walk_ctx::walk_ctx_err;
use crate::metacache_walk::directory_listing::DirectoryListing;
use crate::metacache_walk::walk_dir_state::WalkDirState;

impl<'a> WalkDirState<'a> {
// A metadata file that could not be read is skipped; one that vanished or was cut short is not worth a log line.
    pub(super) fn log_unless_truncated(&self, err: &Error, once: bool) {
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
    pub(super) async fn process_entry(&mut self, listing: &DirectoryListing, directory_stack: &mut Vec<String>, entry: &str) -> Result<()> {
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

pub(super) async fn send_legacy_or_queue(&mut self, directory_stack: &mut Vec<String>, mut meta: MetaCacheEntry, is_dir_object: bool) -> Result<()> {
        if self.legacy
            && let Ok(metadata) = self.read_legacy_meta(&path_join(&[&self.volume_dir, &meta.name, XL_STORAGE_FORMAT_FILE_V1])) {
                meta.metadata = metadata;
                // It was an object
                return self.send(meta).await;
            }

        // NOT an object, append to stack (with slash)
        // If dirObject, but no metadata (which is unexpected) we skip it.
        // TODO(compile): needs isDirEmpty on non-unix (see requests.txt)
        if !is_dir_object && self.is_prefix(&meta.name) {
            directory_stack.push(meta.name + SLASH_PATH_SEPARATOR);
        }
        Ok(())
    }

// Whether a directory without metadata is a prefix: it is not empty, and not only the data a stopped delete left.
    fn is_prefix(&mut self, name: &str) -> bool {
        let host = &*self.storage.host;
        let path = path_join(&[&self.volume_dir, name]);
        !is_dir_empty(host, &path, self.legacy_fs) && !holds_only_left_over_data(host, &path, &mut self.holds_keys)
    }

// Sends a directory entry, and scans the folder (in sort order where we are) when the walk is recursive; the
    // scan's own error is handed back for the caller to judge.
    pub(super) async fn visit_directory(&mut self, directory: String) -> Result<Option<Error>> {
        self.out_send(MetaCacheEntry { name: directory.clone(), ..Default::default() }).await?;
        if self.options.recursive {
            return Ok(self.scan_dir(directory).await.err());
        }
        Ok(None)
    }

// If directory entry on stack before this name, pop it now.
    pub(super) async fn finish_directories_before(&mut self, directory_stack: &mut Vec<String>, name: &str) -> Result<()> {
        while let Some(directory) = directory_stack.last().filter(|top| top.as_str() < name).cloned() {
            self.visit_directory_logging_scan_error(directory).await?;
            directory_stack.pop();
        }
        Ok(())
    }

// Visits a directory; an error of its scan is logged, except a canceled context which ends the walk.
    pub(super) async fn visit_directory_logging_scan_error(&mut self, directory: String) -> Result<()> {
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
    pub(super) async fn flush_directories(&mut self, directory_stack: &mut Vec<String>) -> Result<()> {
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
