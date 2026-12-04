use crate::internal::ioutil as xioutil;
use crate::cmd::os_instrumented::{
    remove_entries,
    rename,
};
use crate::cmd::os_reliable::{remove_directory_tree, rename_all};
use crate::cmd::xl_storage::err_error::almost_filled;
use crate::domain::kernel::cachevalue::Cache;
use crate::host::XlStorageHost;
use s3lite_kernel::domain::kernel::objnames::{
    SLASH_SEPARATOR, encode_dir_object, has_suffix,
};
use s3lite_types::cmd::{DiskInfo, is_sys_err_no_space};
use crate::prelude::Result;
use s3lite_ctx::Ctx;
use crate::domain::kernel::pathx;
use s3lite_types::reloc::misc::must_get_uuid;
use crate::cmd::xl_storage::XlStorage;
use std::sync::Arc;
use tokio::sync::mpsc;

// A deadline can release the caller while the filesystem operation is still running.
struct Trash {
    host: Arc<dyn XlStorageHost>,
    directory: String,
    meta_dir: String,
    disk_info_cache: Arc<Cache<DiskInfo>>,
    immediate_purge: mpsc::Sender<String>,
}

impl Trash {
    fn move_file(&self, file_path: &str, recursive: bool, immediate_purge: bool) -> Result<()> {
        let target_path = pathx::join(&[&self.directory, &must_get_uuid()]);

        let error: Result<()>;
        if recursive {
            error = rename_all(&*self.host, file_path, &target_path, &self.meta_dir);
        } else {
            error = rename(&*self.host, file_path, &target_path);
        }

        let mut target_path2 = String::new();
        if immediate_purge && has_suffix(file_path, SLASH_SEPARATOR) {
            // With immediate purge also attempt deleting for `__XL_DIR__` folder/directory objects.
            target_path2 = pathx::join(&[&self.directory, &must_get_uuid()]);
            let _ = rename_all(&*self.host, &encode_dir_object(file_path), &target_path2, &self.meta_dir);
        }

        // ENOSPC is a valid error from rename(); remove instead of rename in that case. It reaches this point as the raw
        // error of the OS (rename and the directory creation of renameAll answer no storage error for it), so no
        // storage error DiskFull is told apart here.
        if let Err(err) = &error
            && is_sys_err_no_space(err) {
                // Avoid the immediate purge since not needed
                return if recursive { remove_directory_tree(&*self.host, file_path) } else { remove_entries(&*self.host, file_path) };
            }

        error?;

        // immediately purge the target
        if immediate_purge || self.disk_info_cache.get_value().is_ok_and(|info| almost_filled(&info)) {
            self.purge_trash_targets([target_path, target_path2]);
        }
        Ok(())
    }

// Hands the targets that were moved to the trash over to the immediate purge.
    fn purge_trash_targets(&self, targets: [String; 2]) {
        for target in targets {
            if target == "" {
                continue;
            }
            if self.immediate_purge.try_send(target.clone()).is_err() {
                // Too much back pressure, we will perform the delete
                // blocking at this point we need to serialize operations.
                let _ = remove_directory_tree(&*self.host, &target);
            }
        }
    }
}

impl XlStorage {
pub(crate) async fn read_all_data(&self, ctx: &Ctx, volume: &str, volume_dir: &str, file_path: &str) -> Result<Vec<u8>> {
        let (data, _) = self.read_all_data_with_dm_time(ctx, volume, volume_dir, file_path)?;
        Ok(data)
    }

pub(crate) async fn move_to_trash(&self, file_path: &str, recursive: bool, immediate_purge: bool) -> Result<()> {
        let w = xioutil::new_deadline_worker(self.host.drive_max_timeout());
        w.run(self.trash_job(file_path, recursive, immediate_purge)).await
    }

    fn trash_job(&self, file_path: &str, recursive: bool, immediate_purge: bool) -> impl FnOnce() -> Result<()> + Send + 'static {
        let trash = Trash {
            host: self.host.clone(),
            directory: pathx::join(&[&self.drive_path, self.sys.trash()]),
            meta_dir: pathx::join(&[&self.drive_path, self.sys.meta()]),
            disk_info_cache: self.disk_info_cache.clone(),
            immediate_purge: self.immediate_purge.clone(),
        };
        let file_path = file_path.to_string();
        move || trash.move_file(&file_path, recursive, immediate_purge)
    }
}

#[cfg(test)]
#[path = "xl_storage_move_tests.rs"]
mod tests;
